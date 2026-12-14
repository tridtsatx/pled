//! Interrupt running turns and fence queued admissions against replay.

use std::sync::Arc;

use pled_harness_types::AgentId;

use super::Session;
use crate::admission_stop::AdmissionStop;
use crate::agent::Agent;

impl Session {
    async fn cancel_admissions(&self, terminal_stop: AdmissionStop) {
        let admissions = match self
            .store
            .load_message_admissions_for_session(&self.id)
            .await
        {
            Ok(admissions) => admissions,
            Err(error) => {
                log::warn!("failed to load admissions for cancel fence: {error}");
                return;
            }
        };
        let ids = admissions
            .into_iter()
            .filter(|admission| {
                admission.state != pled_harness_store::MessageAdmissionState::Terminal
            })
            .map(|admission| {
                if let Some(agent) = self.agent_for_host(&admission.agent) {
                    agent.cancel_admission(&admission.message_id);
                }
                admission.message_id
            })
            .collect::<Vec<_>>();
        self.mark_admissions_terminal(ids, terminal_stop).await;
    }
    /// Cancel the main agent's running turn (history kept).
    pub fn interrupt(&self) {
        // Before the token: what the cancelled calls leave running must not
        // restart the agent once the turn has unwound (`may_start_own_turn`).
        if let Some(main) = self.main_agent() {
            main.note_user_interrupt();
        }
        // Token first: a parked permission waiter must see the cancellation
        // (its biased cancel arm then beats the dropped-sender arm, so the
        // deny reason lands as "interrupted", not "aborted"). Whatever it had
        // not reached yet is cleaned up below.
        if let Some(main) = self.main_agent()
            && let Some(cancel) = main
                .cancel
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .as_ref()
        {
            cancel.cancel();
        }
        // A question the turn is blocked on has to go with the turn, or the tool
        // call keeps waiting for an answer nobody will give now.
        self.cancel_questions_for(&AgentId::main());
        // Same for a pending permission: without this the entry stays in the
        // pending map and its transcript cell never resolves, which can shadow
        // a later live request in clients.
        self.cancel_permissions_for(&AgentId::main());
    }

    /// Cancel the main agent's turn and stop every live subagent
    /// (`Request::InterruptAll`). The main agent keeps `Interrupt` semantics
    /// (lands `Idle`); subagents land `Stopped` with their history retained.
    pub async fn interrupt_all(&self) {
        let main = self.main_agent();
        if let Some(main) = &main {
            main.invalidate_turn_generation();
            let _ = main.cancel_admission_turn();
        }
        self.interrupt();
        let main_turn = match &main {
            Some(main) => Some(main.turn_lock.lock().await),
            None => None,
        };
        let _submit_guard = self.submit_lock.lock().await;
        if let Some(main) = &main {
            self.sweep_main_admissions(main).await;
        }
        self.cancel_admissions(AdmissionStop::Interrupted).await;
        let sub_ids: Vec<AgentId> = self
            .agents
            .read()
            .map(|a| {
                a.values()
                    .filter(|agent| !agent.id().is_main() && agent.status().is_live())
                    .map(|agent| agent.id())
                    .collect()
            })
            .unwrap_or_default();
        for id in sub_ids {
            if let Err(e) = self.stop_agent(&id).await {
                log::warn!(
                    "interrupt_all: failed to stop agent {id} in {}: {e}",
                    self.id
                );
            }
        }
        let recovery = self.take_all_recovery_admissions();
        let mut recovery_ids = Vec::with_capacity(recovery.len());
        for (agent_id, admission) in recovery {
            if let Some(agent) = self.agent_for_host(&agent_id) {
                agent.cancel_admission(&admission);
            }
            recovery_ids.push(admission);
        }
        self.mark_admissions_terminal(recovery_ids, AdmissionStop::Interrupted)
            .await;
        if let (Some(main), Some(turn)) = (&main, main_turn) {
            let _turn = turn;
            self.sweep_main_admissions(main).await;
        }
        self.cancel_admissions(AdmissionStop::Interrupted).await;
    }

    /// Drop everything the main agent was still holding for a user message:
    /// the admission it is answering, messages persisted but not yet folded in,
    /// queued injections and the recovery backlog.
    pub(crate) async fn sweep_main_admissions(&self, main: &Arc<Agent>) {
        let _ = main.cancel_admission_turn();
        let pending = main.discard_pending_user_messages();
        for admission in &pending {
            main.cancel_admission(admission);
        }
        self.mark_admissions_terminal(pending, AdmissionStop::Interrupted)
            .await;
        main.injections.clear();
        let recovery = self.take_recovery_admissions(&main.id());
        for admission in &recovery {
            main.cancel_admission(admission);
        }
        self.mark_admissions_terminal(recovery, AdmissionStop::Interrupted)
            .await;
    }
}
