//! Move a running main turn to a background agent and install its replacement.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use pled_harness_tools::ToolRegistry;
use pled_harness_types::{AgentId, AgentInfo};

use super::Session;
use crate::CoreError;
use crate::agent::Agent;

struct DetachPlan {
    new_id: AgentId,
    detached_info: AgentInfo,
    detached_tools: ToolRegistry,
    fresh_main: Arc<Agent>,
    turn_prompt: Option<String>,
}

fn detached_message_rows(main: &Agent) -> Vec<(u64, Arc<pled_harness_types::Message>)> {
    let mut rows = main
        .history
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .rows();
    let pending = main.persisted_pending_user_messages();
    let excluded_seqs = main.discarded_message_seqs();
    rows.retain(|(seq, _)| !excluded_seqs.contains(seq));
    rows.extend(pending);
    rows.sort_unstable_by_key(|(seq, _)| *seq);
    rows
}

impl Session {
    fn prepare_detach(&self, main: &Arc<Agent>) -> DetachPlan {
        let history_before = main
            .history_before_turn
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let prior_history = history_before.unwrap_or_else(|| {
            let history = main.history.lock().unwrap_or_else(|p| p.into_inner());
            let mut rows = history.rows();
            rows.pop();
            let estimated_tokens = rows
                .iter()
                .map(|(_, message)| message.estimate_tokens())
                .sum::<u32>()
                + history
                    .summary
                    .as_deref()
                    .map(pled_harness_types::estimate_tokens)
                    .unwrap_or(0);
            let next_seq = rows
                .last()
                .map(|(seq, _)| seq.saturating_add(1))
                .unwrap_or_else(|| history.summary_upto.saturating_add(1));
            crate::agent::History {
                message_seqs: rows.iter().map(|(seq, _)| *seq).collect(),
                free_seqs: Default::default(),
                messages: rows.into_iter().map(|(_, message)| message).collect(),
                next_seq,
                summary: history.summary.clone(),
                summary_upto: history.summary_upto,
                estimated_tokens,
                ..Default::default()
            }
        });
        let turn_prompt = {
            let history = main.history.lock().unwrap_or_else(|p| p.into_inner());
            history
                .messages
                .iter()
                .rev()
                .find(|message| message.role == pled_harness_types::Role::User)
                .map(|message| message.text())
        };
        let new_id = AgentId::generate();
        let name = {
            let count = self.agents.read().map(|agents| agents.len()).unwrap_or(1);
            format!("agent-{count}")
        };
        let mut detached_info = main.info();
        detached_info.id = new_id.clone();
        detached_info.name = name;
        detached_info.kind = pled_harness_types::AgentKind::Sub;
        detached_info.parent = Some(AgentId::main());

        let detached_tools = {
            let tools = self.tools.read().unwrap_or_else(|p| p.into_inner());
            let names = pled_harness_tools::subagent_tool_names(&tools);
            tools.subset(names.iter().map(String::as_str))
        };
        let main_tools = pled_harness_tools::orchestrator_tools(
            &self.tools.read().unwrap_or_else(|p| p.into_inner()),
            self.fusion_active(),
        );
        let fresh_main_info = pled_harness_types::AgentInfo {
            id: AgentId::main(),
            name: "main".to_string(),
            kind: pled_harness_types::AgentKind::Main,
            status: pled_harness_types::AgentStatus::Idle,
            activity: None,
            started_at_ms: pled_harness_types::now_ms(),
            finished_at_ms: None,
            tokens_in: 0,
            tokens_out: 0,
            model: detached_info.model.clone(),
            effort: detached_info.effort,
            parent: None,
            summary: None,
            error: None,
        };
        let fresh_transcript = crate::transcript::TranscriptState::from_rows(
            &AgentId::main(),
            &prior_history.rows(),
            self.config.session.history_page as usize * 2,
        );

        DetachPlan {
            new_id,
            detached_info,
            detached_tools,
            fresh_main: Arc::new(Agent::new_with_transcript(
                AgentId::main(),
                fresh_main_info,
                prior_history,
                main_tools,
                fresh_transcript,
                None,
            )),
            turn_prompt,
        }
    }

    async fn persist_detached_messages(&self, main: &Agent) -> Result<(), CoreError> {
        for (seq, message) in detached_message_rows(main) {
            self.append_agent_message(main, seq, &message).await?;
        }
        Ok(())
    }

    fn commit_detach(
        &self,
        main: &Arc<Agent>,
        plan: DetachPlan,
    ) -> Result<(AgentId, AgentInfo), CoreError> {
        if self.closed.load(Ordering::SeqCst) || main.stop_requested() {
            return Err(CoreError::Invalid("session is closed".into()));
        }
        if !main.is_running() {
            return Err(CoreError::Invalid(
                "main turn ended before detach commit".to_string(),
            ));
        }
        let mut agents = self.agents.write().unwrap_or_else(|p| p.into_inner());
        let current = agents.get(&AgentId::main()).cloned();
        if !current.is_some_and(|current| Arc::ptr_eq(&current, main)) || !main.id().is_main() {
            return Err(CoreError::Invalid(
                "main agent changed before detach commit".to_string(),
            ));
        }

        let DetachPlan {
            new_id,
            detached_info,
            detached_tools,
            fresh_main,
            turn_prompt,
        } = plan;
        let old_id = main.id();
        self.reassign_recovery_agent(&old_id, &new_id);
        self.alias_agent(new_id.clone(), main.clone());
        self.permissions.reassign_agent(&old_id, &new_id);
        self.questions.reassign_agent(&old_id, &new_id);
        self.tasks.reassign_owner(&self.id, &old_id, &new_id);
        let mut transcript = main.transcript.lock().unwrap_or_else(|p| p.into_inner());
        main.set_id(new_id.clone());
        // The detached turn keeps what it read; the fresh main (same history) too.
        self.ledger.copy_agent(&old_id, &new_id);
        main.set_prompt(turn_prompt);
        *main.tools.write().unwrap_or_else(|p| p.into_inner()) = detached_tools;
        *main.info.write().unwrap_or_else(|p| p.into_inner()) = detached_info.clone();
        for item in &mut transcript.tail {
            item.agent = new_id.clone();
        }
        for item in transcript.tool_items.values_mut() {
            item.agent = new_id.clone();
        }
        drop(transcript);
        *main
            .history_before_turn
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        agents.insert(new_id.clone(), main.clone());
        // The detached agent cannot answer its former subagents (it has no
        // `agent` tool): their open questions go to the fresh orchestrator.
        crate::rpc::reroute_questions(&agents, main, &fresh_main);
        agents.insert(AgentId::main(), fresh_main);
        Ok((new_id, detached_info))
    }

    /// Detach a running turn on the main agent into a background subagent.
    pub async fn detach_main_turn(self: &Arc<Self>) -> Result<AgentId, CoreError> {
        log::info!(
            "detaching running turn on main agent in session {}",
            self.id
        );
        let _submit_guard = self.submit_lock.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Err(CoreError::Invalid("session is closed".into()));
        }
        let main = self
            .main_agent()
            .ok_or_else(|| CoreError::AgentNotFound(AgentId::main()))?;

        if !main.is_running() {
            log::warn!("failed to detach main turn: no turn is running on the main agent");
            return Err(CoreError::Invalid(
                "no turn is running on the main agent".to_string(),
            ));
        }
        // The detached turn becomes one more live subagent. Checked before the
        // turn's phase: the cap does not depend on it, and a refusal the
        // caller can only fix by freeing a slot must not hide behind the
        // transient one below, which a retry clears.
        if let Err(error) = self.check_live_cap() {
            log::warn!("failed to detach main turn: {error}");
            return Err(error);
        }
        // A turn that holds the agent but has not taken its message yet (or
        // is already winding down) is not one to move: the store rewrite below
        // hands its message to the detached id, and a turn that reads it in
        // between drops it as not its own — the detach then fails, and the
        // message is left with no turn to answer it.
        if main.current_turn().is_none() {
            log::warn!("failed to detach main turn: the turn is starting or ending");
            return Err(CoreError::Invalid(
                "the main agent's turn is starting or ending; detach it while it runs".to_string(),
            ));
        }

        let plan = self.prepare_detach(&main);
        let old_id = main.id();
        let detached_id = plan.new_id.clone();
        let detached_rows = detached_message_rows(&main);
        let (retained_seqs, summary_upto) = {
            let history = plan
                .fresh_main
                .history
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (
                history.message_seqs.clone(),
                history.summary.as_ref().map(|_| history.summary_upto),
            )
        };
        let _message_guard = main.message_write_lock.clone().lock_owned().await;
        self.store
            .detach_agent(
                &self.id,
                &plan.detached_info,
                plan.turn_prompt.as_deref(),
                &detached_rows,
                &retained_seqs,
                summary_upto,
                &old_id,
                &detached_id,
            )
            .await?;

        let (new_id, detached_info) = match self.commit_detach(&main, plan) {
            Ok(result) => result,
            Err(error) => {
                let _ = self
                    .store
                    .rollback_detach(&self.id, &detached_id, &detached_rows, &old_id)
                    .await;
                return Err(error);
            }
        };
        drop(_message_guard);
        if let Err(error) = self.persist_detached_messages(&main).await {
            log::warn!(
                "failed to reconcile detached messages session={} agent={new_id}: {error}",
                self.id
            );
        }

        self.events
            .emit(pled_harness_types::Event::AgentAdded(detached_info));
        if let Some(fresh_main) = self.main_agent() {
            self.events
                .emit(pled_harness_types::Event::AgentUpdated(fresh_main.info()));
            // Questions handed over by the detach wake it like any injection
            // reaching an idle orchestrator; with nothing queued this is a no-op.
            crate::turn::lifecycle::request_turn(self.clone(), fresh_main);
        }

        log::info!(
            "detached running turn on main agent into background subagent {new_id} in session {}",
            self.id
        );

        Ok(new_id)
    }
}

#[cfg(test)]
#[path = "detach_tests.rs"]
mod detach_tests;
