//! Spawn, publish, stop and resume the session's agents.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use pled_harness_tools::AgentSpec;
use pled_harness_types::{AgentId, AgentInfo};

use super::{Session, fork};
use crate::CoreError;
use crate::admission_stop::AdmissionStop;
use crate::agent::Agent;

impl Session {
    /// Persist `info` as `agent`'s row and broadcast it — unless the agent has
    /// left the session. Both happen under the agent's `message_write_lock`,
    /// which `/clear` holds while it drops subagents and purges their rows, so
    /// a write either lands before the purge (and goes with it) or finds the
    /// agent gone. A write that slipped past would bring a cleared subagent
    /// back: its row on the next resume, its card in every rail.
    pub(crate) async fn publish_agent(&self, agent: &Arc<Agent>, info: AgentInfo) {
        let _guard = agent.message_write_lock.clone().lock_owned().await;
        let resident = self
            .agent_for_host(&agent.id())
            .is_some_and(|current| Arc::ptr_eq(&current, agent));
        if !resident {
            return;
        }
        if let Err(e) = self
            .store
            .upsert_agent(&self.id, &info, agent.prompt().as_deref())
            .await
        {
            log::warn!(
                "failed to persist agent {} in session {}: {e}",
                info.id,
                self.id
            );
        }
        self.events
            .emit(pled_harness_types::Event::AgentUpdated(info));
    }

    /// Spawn a subagent (depth 1, `agents.max_live` cap) and start its turn.
    pub async fn spawn_agent(self: &Arc<Self>, spec: AgentSpec) -> Result<AgentId, CoreError> {
        let _submit_guard = self.submit_lock.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Err(CoreError::Invalid("session is closed".into()));
        }
        let parent = self
            .main_agent()
            .ok_or_else(|| CoreError::AgentNotFound(AgentId::main()))?;
        if parent.stop_requested() {
            return Err(CoreError::Invalid("session is closed".into()));
        }
        // Process-wide resource guard (memory/fds) and the per-session live cap:
        // refuse before anything is created.
        self.tasks.admit_agent()?;
        self.check_live_cap()?;
        let parent_info = parent.info();
        let id = AgentId::generate();
        let name = spec.name.unwrap_or_else(|| {
            let count = self.agents.read().unwrap_or_else(|p| p.into_inner()).len();
            format!("agent-{count}")
        });

        // The default is parity: a subagent starts from the orchestrator's own
        // tool set, so nothing has to be restated to give it working tools.
        // `tools` narrows that to an include list and `exclude_tools` subtracts
        // from whichever applies — which is the cheap direction, because at 128
        // subagents every tool schema is re-sent on every step, and dropping the
        // handful a subagent cannot use costs a short list rather than a
        // near-complete one. Exclude wins where both name the same tool.
        let tools = {
            let g = self.tools.read().unwrap_or_else(|p| p.into_inner());
            let mut names: Vec<String> = match &spec.tools {
                Some(allowed) => allowed
                    .iter()
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty())
                    .collect(),
                None => pled_harness_tools::subagent_tool_names(&g),
            };
            // The channel back to the orchestrator is not part of what a kind
            // or a `tools` list narrows: a subagent asked for its status, or
            // blocked on a decision, needs it whatever work it was given.
            // `exclude_tools` can still drop it on purpose.
            for name in pled_harness_tools::builtin::SUBAGENT_ONLY {
                if !names.iter().any(|n| n == name) {
                    names.push((*name).to_string());
                }
            }
            if let Some(dropped) = &spec.exclude_tools {
                let dropped: std::collections::HashSet<&str> = dropped
                    .iter()
                    .map(|n| n.trim())
                    .filter(|n| !n.is_empty())
                    .collect();
                names.retain(|n| !dropped.contains(n.as_str()));
            }
            // Depth 1 is structural, not a preference, so it is enforced after
            // both lists have been applied: no combination of arguments can
            // hand a subagent the means to spawn one.
            let names: Vec<&str> = names
                .iter()
                .map(String::as_str)
                .filter(|n| *n != pled_harness_tools::builtin::agent::NAME)
                .collect();
            g.subset(names)
        };

        let model = spec.model.unwrap_or_else(|| parent_info.model.clone());
        self.providers.check_model_allowed(&model)?;
        self.providers.check_zdr(&model)?;
        // The session's effort is the user's choice (or already its model's profile
        // default): a spawn without one inherits it, clamped to its model below.
        let effort = spec.effort.unwrap_or(parent_info.effort);
        // An inherited effort may not exist on the subagent's model.
        let effort = self.clamp_effort_for(&model, effort).await;

        let parent_is_agy = parent_info.model.provider == pled_harness_transport::ANTIGRAVITY_ID;
        let child_is_agy = model.provider == pled_harness_transport::ANTIGRAVITY_ID;
        // Antigravity `agy 1.5.24` supports both idle and mid-turn `session/fork`
        // (cancelling any pending tool step in the child). Keep `fork::snapshot` in
        // `history` below so `ensure_external_session` can fall back to text seeding
        // if `session/fork` fails when the child opens its external session.
        let pending_fork = if spec.fork && parent_is_agy && child_is_agy {
            parent
                .persisted_external_session()
                .filter(|ext| ext.transport == pled_harness_transport::ANTIGRAVITY_ID)
                .and_then(|ext| {
                    ext.resume_id().map(|parent_ext_id| {
                        pled_harness_store::ExternalSessionRef::pending_fork(
                            pled_harness_transport::ANTIGRAVITY_ID,
                            parent_ext_id,
                        )
                    })
                })
        } else {
            None
        };

        let mut history = if spec.fork {
            fork::snapshot(&parent)
        } else {
            crate::agent::History::default()
        };

        let now = pled_harness_types::now_ms();
        let info = AgentInfo {
            id: id.clone(),
            name,
            kind: pled_harness_types::AgentKind::Sub,
            status: pled_harness_types::AgentStatus::Idle,
            activity: None,
            started_at_ms: now,
            finished_at_ms: None,
            tokens_in: 0,
            tokens_out: 0,
            model,
            effort,
            parent: Some(parent_info.id),
            summary: None,
            error: None,
        };

        // `session_open`: the store write and the in-memory registration — the
        // stage whose cost grows with what the session already holds, and so the
        // one that would show a fleet degrading as it fills.
        let open_started = std::time::Instant::now();
        let persisted = fork::persist(
            self,
            &info,
            &spec.prompt,
            &tools.names().map(str::to_string).collect::<Vec<_>>(),
            &mut history,
        )
        .await;
        pled_harness_types::record_launch_session_open(open_started.elapsed());
        persisted?;

        if self.closed.load(Ordering::SeqCst) || parent.stop_requested() {
            let mut stopped = info;
            stopped.status = pled_harness_types::AgentStatus::Stopped;
            stopped.finished_at_ms = Some(pled_harness_types::now_ms());
            let _ = self
                .store
                .upsert_agent(&self.id, &stopped, Some(spec.prompt.as_str()))
                .await;
            return Err(CoreError::Invalid("session is closed".into()));
        }

        let agent = Arc::new(Agent::new(
            id.clone(),
            info.clone(),
            history,
            tools,
            self.config.session.history_page,
            Some(spec.prompt),
        ));
        if let Some(fork_ref) = pending_fork {
            agent.set_persisted_external_session(Some(fork_ref.clone()));
            if let Err(err) = self
                .store
                .set_agent_external_session(&self.id, &id, Some(&fork_ref))
                .await
            {
                log::warn!(
                    "failed to persist pending antigravity fork for agent {id} in session {}: {err}",
                    self.id
                );
            }
        }

        let mut agents = self.agents.write().unwrap_or_else(|p| p.into_inner());
        if self.closed.load(Ordering::SeqCst) || parent.stop_requested() {
            drop(agents);
            agent.request_stop();
            agent.set_status(pled_harness_types::AgentStatus::Stopped, None);
            let stopped = agent.info();
            let _ = self
                .store
                .upsert_agent(&self.id, &stopped, agent.prompt().as_deref())
                .await;
            return Err(CoreError::Invalid("session is closed".into()));
        }
        agents.insert(id.clone(), agent.clone());
        // Starts the clock the turn loop reads for time-to-first-token. Set
        // right after registration — as late as possible while still preceding
        // the provider call.
        agent.mark_spawned_at(std::time::Instant::now());
        drop(agents);

        self.events
            .emit(pled_harness_types::Event::AgentAdded(info));
        crate::turn::lifecycle::start_turn(self.clone(), agent);

        Ok(id)
    }

    /// Re-drive a `Stopped` agent on the user's behalf — whoever stopped it.
    pub async fn continue_agent(self: &Arc<Self>, id: &AgentId) -> Result<(), CoreError> {
        self.continue_agent_by(id, crate::rpc::Consent::Own).await
    }

    /// Re-drive a `Stopped` agent: append the resume nudge to its retained
    /// history and start a fresh turn on a new cancel token — the same path
    /// `spawn_agent` takes. Errors while the agent is still running (let the
    /// stop land first) or already in a terminal state, and for an agent the
    /// user stopped without their `consent` to lift that stop: it is the
    /// user's to resume. A stop or a close landing meanwhile wins
    /// (`rpc::resume` does the same).
    pub(crate) async fn continue_agent_by(
        self: &Arc<Self>,
        id: &AgentId,
        consent: crate::rpc::Consent,
    ) -> Result<(), CoreError> {
        let _submit_guard = self.submit_lock.lock().await;
        let agent = self
            .agent(id)
            .ok_or_else(|| CoreError::AgentNotFound(id.clone()))?;
        // Read before anything is checked: a stop or a close from here on
        // moves it, and the resume yields to it where it would take effect.
        let generation = agent.turn_generation();
        if self.closed.load(Ordering::SeqCst) {
            return Err(CoreError::Invalid("session is closed".into()));
        }
        if agent.is_running() {
            return Err(CoreError::Invalid(format!("agent {id} is still running")));
        }
        if agent.status() != pled_harness_types::AgentStatus::Stopped {
            return Err(CoreError::Invalid(format!(
                "agent {id} is not stopped (status: {:?})",
                agent.status()
            )));
        }
        if agent.mailbox.held_by_user(consent) {
            return Err(CoreError::Invalid(crate::rpc::kept_stopped(id, consent)));
        }
        // A stopped agent is not live; continuing it makes it live again.
        self.check_live_cap()?;

        let message_guard = agent.message_write_lock.clone().lock_owned().await;
        let current = self
            .agent(id)
            .ok_or_else(|| CoreError::AgentNotFound(id.clone()))?;
        if !Arc::ptr_eq(&current, &agent)
            || agent.turn_generation() != generation
            || agent.status() != pled_harness_types::AgentStatus::Stopped
            || self.closed.load(Ordering::SeqCst)
        {
            return Err(CoreError::Invalid(format!(
                "agent {id} changed before resume"
            )));
        }

        agent.commit_pending_user_messages();
        let (seq, arc_msg) = agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(pled_harness_types::Message::user(
                "[resumed by orchestrator: continue your task]",
            ));
        self.store
            .append_message(&self.id, &agent.id(), seq, &arc_msg)
            .await?;
        let current = self
            .agent(id)
            .ok_or_else(|| CoreError::AgentNotFound(id.clone()))?;
        if !Arc::ptr_eq(&current, &agent)
            || agent.turn_generation() != generation
            || self.closed.load(Ordering::SeqCst)
        {
            return Err(CoreError::Invalid(format!(
                "agent {id} changed during resume"
            )));
        }

        #[cfg(test)]
        crate::rpc::hooks::run(id, crate::rpc::hooks::Point::ContinueCommitted);
        // Every await is behind: the resume takes effect here, or yields to a
        // stop or a close that came in meanwhile.
        let lifted = if self.closed.load(Ordering::SeqCst) {
            crate::rpc::Lift::Superseded
        } else {
            agent.mailbox.lift_stop(&agent, generation)
        };
        let crate::rpc::Lift::Lifted { was } = lifted else {
            return Err(CoreError::Invalid(format!(
                "agent {id} was stopped again before it resumed"
            )));
        };

        let item = pled_harness_types::TranscriptItem {
            seq: crate::transcript::store_item_seq(seq, 0),
            agent: id.clone(),
            ts_ms: pled_harness_types::now_ms(),
            kind: pled_harness_types::TranscriptKind::Notice {
                level: pled_harness_types::ToastLevel::Info,
                text: "resumed by orchestrator".to_string(),
            },
        };
        agent
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .upsert_message(item.clone(), seq);
        self.events.emit(pled_harness_types::Event::ItemAdded(item));
        agent.reset_steps();
        agent.set_status(pled_harness_types::AgentStatus::Idle, None);
        self.events
            .emit(pled_harness_types::Event::AgentUpdated(agent.info()));
        crate::turn::lifecycle::start_turn(self.clone(), agent.clone());
        if was.is_some() {
            crate::rpc::persist_stop_origin(self, &agent).await;
        }
        drop(message_guard);
        Ok(())
    }

    /// Stop an agent on the user's behalf (the GUI, `InterruptAll`, a clear):
    /// the orchestrator may not resume it without asking the user.
    pub async fn stop_agent(&self, id: &AgentId) -> Result<(), CoreError> {
        self.stop_agent_by(id, crate::rpc::StopOrigin::User).await
    }

    pub(crate) async fn stop_agent_by(
        &self,
        id: &AgentId,
        origin: crate::rpc::StopOrigin,
    ) -> Result<(), CoreError> {
        let agent = self
            .agent(id)
            .ok_or_else(|| CoreError::AgentNotFound(id.clone()))?;
        let expected_id = agent.id();
        // First, under the lock `agent send` decides under and in one step
        // with a move of the turn generation: from here no answer is handed
        // to a question this stop is about to cancel, and no resume under way
        // takes effect.
        agent.mailbox.note_stop(&agent, origin);
        let _message_guard = agent.message_write_lock.clone().lock_owned().await;
        let current = self.agent(&expected_id);
        if !current.is_some_and(|current| Arc::ptr_eq(&current, &agent)) {
            agent.request_stop();
            return Err(CoreError::AgentNotFound(expected_id));
        }
        agent.request_stop();
        let mut admissions = agent.discard_pending_user_messages();
        if let Some(admission) = agent.cancel_admission_turn() {
            admissions.push(admission);
        }
        for admission in &admissions {
            agent.cancel_admission(admission);
        }
        self.mark_admissions_terminal(admissions, AdmissionStop::Interrupted)
            .await;
        agent.injections.clear();
        agent.set_status(pled_harness_types::AgentStatus::Stopped, None);
        if let Some(cancel) = agent
            .cancel
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            cancel.cancel();
        }
        self.cancel_questions_for(&expected_id);
        self.cancel_permissions_for(&expected_id);
        self.ledger.release_agent(&expected_id);
        agent.close_external_session().await;
        self.mark_admissions_terminal(
            self.take_recovery_admissions(&expected_id),
            AdmissionStop::Interrupted,
        )
        .await;
        let info = agent.info();
        let _ = self
            .store
            .upsert_agent(&self.id, &info, agent.prompt().as_deref())
            .await;
        crate::rpc::persist_stop_origin(self, &agent).await;
        self.events
            .emit(pled_harness_types::Event::AgentUpdated(info));
        Ok(())
    }
}
