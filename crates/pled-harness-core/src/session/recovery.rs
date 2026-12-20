//! Queue, reconcile and replay durable message admissions after a restart.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use pled_harness_types::{AgentId, TurnId};

use super::{MAX_RECOVERY_ADMISSIONS, Session};
use crate::CoreError;
use crate::admission_stop::{AdmissionStop, turn_stop_from_stored};
use crate::agent::Agent;

enum RecoveryResponseState {
    Missing,
    Incomplete { dangling_tools: bool },
    Complete,
}

impl Session {
    pub(crate) fn queue_recovery_admissions(
        &self,
        agent: &AgentId,
        admissions: impl IntoIterator<Item = String>,
    ) {
        self.enqueue_recovery_admissions(agent, admissions, false);
    }

    /// Re-queue an admission whose claim failed. It goes back to the head: the
    /// turn it belonged to gave up on it first, so replaying it before anything
    /// queued after it keeps the recovery order the store asked for. Reports
    /// whether the admission was newly queued — an already-queued one is left
    /// where it is rather than duplicated.
    pub(crate) fn queue_recovery_admission_first(
        &self,
        agent: &AgentId,
        admission: String,
    ) -> bool {
        self.enqueue_recovery_admissions(agent, [admission], true)
    }

    fn enqueue_recovery_admissions(
        &self,
        agent: &AgentId,
        admissions: impl IntoIterator<Item = String>,
        front: bool,
    ) -> bool {
        let mut queued_any = false;
        let mut queue = self
            .recovery_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for admission in admissions {
            if queue.iter().any(|(queued_agent, queued_admission)| {
                queued_agent == agent && queued_admission == &admission
            }) {
                continue;
            }
            if queue.len() >= MAX_RECOVERY_ADMISSIONS {
                log::warn!(
                    "recovery admission queue reached capacity {MAX_RECOVERY_ADMISSIONS} for session {}",
                    self.id
                );
                if front {
                    queue.pop_back();
                } else {
                    break;
                }
            }
            if front {
                queue.push_front((agent.clone(), admission));
            } else {
                queue.push_back((agent.clone(), admission));
            }
            queued_any = true;
        }
        queued_any
    }

    pub(crate) fn take_recovery_admission(&self, agent: &AgentId) -> Option<String> {
        let mut queue = self
            .recovery_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let index = queue
            .iter()
            .position(|(queued_agent, _)| queued_agent == agent)?;
        queue.remove(index).map(|(_, admission)| admission)
    }

    pub(crate) fn take_all_recovery_admissions(&self) -> Vec<(AgentId, String)> {
        let mut queue = self
            .recovery_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.drain(..).collect()
    }

    pub(crate) fn reassign_recovery_agent(&self, from: &AgentId, to: &AgentId) {
        let mut queue = self
            .recovery_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (agent, _) in &mut *queue {
            if agent == from {
                *agent = to.clone();
            }
        }
    }

    pub(crate) fn take_recovery_admissions(&self, agent: &AgentId) -> Vec<String> {
        let mut queue = self
            .recovery_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut admissions = Vec::new();
        queue.retain(|(queued_agent, admission)| {
            if queued_agent == agent {
                admissions.push(admission.clone());
                false
            } else {
                true
            }
        });
        admissions
    }

    /// Write `stop` as the terminal state of every admission. A failed write is
    /// logged and the rest still go through; there is no retry loop, because a
    /// disk error does not heal in milliseconds. The row stays non-terminal and
    /// the next resume treats it as unresolved.
    pub(crate) async fn mark_admissions_terminal(
        &self,
        admissions: impl IntoIterator<Item = String>,
        stop: AdmissionStop,
    ) {
        for admission in admissions {
            if let Err(error) = self
                .store
                .mark_message_admission_terminal(
                    &self.id,
                    &admission,
                    Some(stop.as_str()),
                    stop.error_message(),
                )
                .await
            {
                log::warn!(
                    "failed to mark admission {admission} of session {} {}: {error}",
                    self.id,
                    stop.as_str()
                );
            }
        }
    }

    pub(super) async fn redrive_admission(
        self: &Arc<Self>,
        main: &Arc<Agent>,
        admission: &pled_harness_store::MessageAdmission,
    ) -> Result<(), CoreError> {
        if let Some(seq) = admission.message_seq {
            let restored = {
                let history = main.history.lock().unwrap_or_else(|p| p.into_inner());
                history.message_seqs.contains(&seq)
            };
            if !restored && let Some(message) = self.load_message_row(&admission.agent, seq).await?
            {
                main.history
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .restore_row(seq, message);
            }
        }
        let acp_admission = admission.message_id.starts_with("acp-");
        if let Some(current) = main.admission_turn(&admission.message_id) {
            if acp_admission {
                self.emit_admission_boundary(
                    main,
                    &admission.message_id,
                    Some(current.turn),
                    current.stop,
                );
            }
            return Ok(());
        }
        if acp_admission
            && admission.state == pled_harness_store::MessageAdmissionState::Running
            && main.is_running()
        {
            self.emit_admission_boundary(
                main,
                &admission.message_id,
                admission.turn_id.clone(),
                None,
            );
            return Ok(());
        }
        if acp_admission && admission.state == pled_harness_store::MessageAdmissionState::Terminal {
            let stop = turn_stop_from_stored(
                admission.terminal_stop.as_deref(),
                admission.terminal_error.as_deref(),
            );
            self.emit_admission_boundary(
                main,
                &admission.message_id,
                admission.turn_id.clone(),
                Some(stop),
            );
            return Ok(());
        }
        if admission.state == pled_harness_store::MessageAdmissionState::Running
            && main.is_running()
        {
            return Ok(());
        }
        if let Some(seq) = admission.message_seq
            && self.recovery_response_complete(main, seq).await?
        {
            self.store
                .mark_message_admission_terminal(
                    &self.id,
                    &admission.message_id,
                    Some(AdmissionStop::Recovered.as_str()),
                    None,
                )
                .await?;
            if acp_admission {
                self.emit_admission_boundary(
                    main,
                    &admission.message_id,
                    admission.turn_id.clone(),
                    Some(pled_harness_types::TurnStop::Completed),
                );
            }
            return Ok(());
        }
        crate::turn::lifecycle::start_turn_or_steer(
            self.clone(),
            main.clone(),
            Some(admission.message_id.as_str()),
        )
        .await
    }

    fn emit_admission_boundary(
        &self,
        main: &Arc<Agent>,
        message_id: &str,
        turn_id: Option<TurnId>,
        stop: Option<pled_harness_types::TurnStop>,
    ) {
        let turn = turn_id.unwrap_or_else(|| TurnId::new(format!("trn_{message_id}")));
        self.events.emit(pled_harness_types::Event::TurnStarted {
            agent: main.id(),
            turn: turn.clone(),
        });
        if let Some(stop) = stop {
            self.events.emit(pled_harness_types::Event::TurnEnded {
                agent: main.id(),
                turn,
                usage: None,
                stop,
            });
        }
    }

    fn recovery_response_state(main: &Agent, message_seq: u64) -> RecoveryResponseState {
        let rows = main
            .history
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .rows();
        let mut unanswered = HashSet::new();
        let mut saw_assistant = false;
        for (seq, message) in rows {
            if seq <= message_seq {
                continue;
            }
            match message.role {
                pled_harness_types::Role::Assistant => {
                    saw_assistant = true;
                    let tool_uses = message
                        .tool_uses()
                        .map(|(call_id, _, _)| call_id.clone())
                        .collect::<Vec<_>>();
                    if tool_uses.is_empty() {
                        return if unanswered.is_empty() {
                            RecoveryResponseState::Complete
                        } else {
                            RecoveryResponseState::Incomplete {
                                dangling_tools: true,
                            }
                        };
                    }
                    unanswered.extend(tool_uses);
                }
                pled_harness_types::Role::Tool => {
                    for block in &message.content {
                        if let pled_harness_types::ContentBlock::ToolResult { call_id, .. } = block
                        {
                            unanswered.remove(call_id);
                        }
                    }
                }
                pled_harness_types::Role::User | pled_harness_types::Role::System => {}
            }
        }
        if !saw_assistant {
            RecoveryResponseState::Missing
        } else {
            RecoveryResponseState::Incomplete {
                dangling_tools: !unanswered.is_empty(),
            }
        }
    }

    async fn recovery_response_complete(
        self: &Arc<Self>,
        agent: &Arc<Agent>,
        message_seq: u64,
    ) -> Result<bool, CoreError> {
        match Self::recovery_response_state(agent, message_seq) {
            RecoveryResponseState::Complete => Ok(true),
            RecoveryResponseState::Incomplete {
                dangling_tools: true,
            } => {
                crate::turn::tools::stub_dangling_tool_calls(self, agent).await;
                Ok(false)
            }
            RecoveryResponseState::Missing | RecoveryResponseState::Incomplete { .. } => Ok(false),
        }
    }

    pub(crate) async fn recover_message_admissions(self: &Arc<Self>) -> Result<(), CoreError> {
        let mut grouped: HashMap<AgentId, Vec<pled_harness_store::MessageAdmission>> =
            HashMap::new();
        for admission in self
            .store
            .load_message_admissions_for_session(&self.id)
            .await?
        {
            if admission.state == pled_harness_store::MessageAdmissionState::Terminal {
                if let Some(agent) = self.agent_for_host(&admission.agent)
                    && let Some(turn) = admission.turn_id.clone()
                {
                    let stop = turn_stop_from_stored(
                        admission.terminal_stop.as_deref(),
                        admission.terminal_error.as_deref(),
                    );
                    agent.seed_terminal_turn(&turn, &stop);
                }
                continue;
            }
            grouped
                .entry(admission.agent.clone())
                .or_default()
                .push(admission);
        }
        for (agent_id, mut admissions) in grouped {
            let Some(agent) = self.agent_for_host(&agent_id) else {
                continue;
            };
            if agent.stop_requested() {
                continue;
            }
            admissions.sort_by_key(|admission| admission.message_seq.unwrap_or(u64::MAX));
            let mut unresolved = Vec::with_capacity(admissions.len());
            for admission in admissions {
                if agent.admission_turn(&admission.message_id).is_some() {
                    continue;
                }
                if let Some(seq) = admission.message_seq {
                    if let Some(message) = self.load_message_row(&agent_id, seq).await? {
                        agent
                            .history
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .restore_row(seq, message);
                    }
                    if !agent.is_running() && self.recovery_response_complete(&agent, seq).await? {
                        self.store
                            .mark_message_admission_terminal(
                                &self.id,
                                &admission.message_id,
                                Some(AdmissionStop::Recovered.as_str()),
                                None,
                            )
                            .await?;
                        continue;
                    }
                }
                unresolved.push(admission);
            }
            if agent.is_running() {
                self.queue_recovery_admissions(
                    &agent_id,
                    unresolved.into_iter().map(|admission| admission.message_id),
                );
                continue;
            }
            if let Some(admission) = unresolved.first() {
                self.queue_recovery_admissions(
                    &agent_id,
                    unresolved
                        .iter()
                        .skip(1)
                        .map(|admission| admission.message_id.clone()),
                );
                crate::turn::lifecycle::start_turn_or_steer(
                    self.clone(),
                    agent.clone(),
                    Some(admission.message_id.as_str()),
                )
                .await?;
            }
        }
        Ok(())
    }

    /// One persisted message row, addressed by its seq. A keyset page of one
    /// instead of the agent's whole history: admission recovery needs single
    /// rows, and a long session's history is tens of thousands of messages.
    pub(crate) async fn load_message_row(
        &self,
        agent: &AgentId,
        seq: u64,
    ) -> Result<Option<Arc<pled_harness_types::Message>>, CoreError> {
        let page = self
            .store
            .load_messages_after(&self.id, agent, seq.checked_sub(1), 1)
            .await?;
        Ok(page
            .rows
            .into_iter()
            .find(|row| row.seq == seq)
            .map(|row| Arc::new(row.message)))
    }
}
