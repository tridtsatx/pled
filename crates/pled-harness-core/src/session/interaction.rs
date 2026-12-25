//! Questions, permission decisions and notices shared with attached clients.

use std::sync::Arc;

use pled_harness_types::{AgentId, PermissionDecision, PermissionId, PermissionRequest};

use super::Session;
use crate::agent::Agent;

impl Session {
    /// Record the answer on the question's transcript item, so the conversation
    /// shows what was asked and what was chosen rather than only the tool result.
    pub fn record_question_answer(
        &self,
        question: &pled_harness_types::Question,
        answer: &pled_harness_types::QuestionAnswer,
    ) {
        let Some(agent) = self.agent_for_host(&question.agent) else {
            return;
        };
        let seq = {
            let transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
            transcript.find_question_seq(&question.id)
        };
        let Some(seq) = seq else {
            return;
        };
        let item = pled_harness_types::TranscriptItem {
            seq,
            agent: question.agent.clone(),
            ts_ms: pled_harness_types::time::now_ms(),
            kind: pled_harness_types::TranscriptKind::Question {
                question: question.clone(),
                answer: Some(answer.clone()),
            },
        };
        agent
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .upsert(item.clone());
        self.events
            .emit(pled_harness_types::Event::ItemUpdated(item));
    }

    /// Tell the main agent that a monitor it started has fired. Injections reach
    /// the model between steps, never mid-stream (spec §6.2).
    pub fn inject_monitor_fired(self: &Arc<Self>, monitor: &pled_harness_types::MonitorInfo) {
        let Some(main) = self.main_agent() else {
            return;
        };
        let text = format!(
            "Monitor {} fired: {}",
            monitor.label,
            monitor.condition.describe()
        );
        self.inject_and_wake(&main, crate::inject::Injection::SystemNotice(text));
    }

    /// Whether `agent` owns a background task that is still running, i.e. one
    /// whose end will be announced to it (`<task_finished>`). A task's owner is
    /// the host agent it was spawned under, which may be an alias of the agent.
    /// A task still in its foreground wait is not counted: it is awaited inside
    /// the call that started it and never announces its end.
    pub(crate) fn has_running_tasks_for(&self, agent: &AgentId) -> bool {
        self.tasks_of_session().iter().any(|task| {
            task.backgrounded
                && !task.status.is_terminal()
                && (task.owner == *agent
                    || self
                        .agent_for_host(&task.owner)
                        .is_some_and(|owner| owner.id() == *agent))
        })
    }

    /// Whether something will wake `agent` once it ends its turn with no tool
    /// calls: an announced task of its own, or — for the main agent — a live
    /// subagent (its report starts a turn) or a live monitor (its firing does).
    /// A subagent is only ever woken by its own tasks.
    pub(crate) fn has_wake_source_for(&self, agent: &Agent) -> bool {
        let id = agent.id();
        if self.has_running_tasks_for(&id) {
            return true;
        }
        id.is_main()
            && (self.scheduler.live_monitor_count() > 0
                || self
                    .agent_infos()
                    .iter()
                    .any(|info| !info.id.is_main() && info.status.is_live()))
    }

    /// Queue an injection for `agent` and, when it is the idle main agent, start
    /// the turn that delivers it. A notice pushed at an idle agent would
    /// otherwise sit in the queue until some unrelated event started a turn.
    /// A subagent is woken only by the end of a task of its own while it waits
    /// for it (live, between turns): otherwise its only driver is its own turn.
    pub(crate) fn inject_and_wake(
        self: &Arc<Self>,
        agent: &Arc<Agent>,
        injection: crate::inject::Injection,
    ) {
        let wake = agent.id().is_main() || (injection.is_task_notice() && agent.status().is_live());
        agent.injections.push(injection);
        if wake && !agent.is_running() && !agent.stop_requested() && agent.may_start_own_turn() {
            crate::turn::lifecycle::request_turn(self.clone(), agent.clone());
        }
    }

    /// Dismiss every question an agent is waiting on, telling clients to drop
    /// their pickers.
    pub fn cancel_questions_for(&self, agent: &AgentId) {
        for question in self.questions.cancel_for_agent(agent) {
            let answer = pled_harness_types::QuestionAnswer::cancelled();
            self.record_question_answer(&question, &answer);
            self.events
                .emit(pled_harness_types::Event::QuestionResolved {
                    question: question.id,
                    answer,
                });
        }
        self.emit_session_status();
    }

    /// Deny every permission `agent` is still waiting on (interrupt/stop_agent).
    /// Dropping the pending entry makes the waiting call resolve to `Deny`, and
    /// each request gets the same `PermissionResolved` + transcript notice an
    /// answered one would — no stale Permission cell left shadowing clients.
    pub fn cancel_permissions_for(&self, agent: &AgentId) {
        for req in self.permissions.cancel_for_agent(agent) {
            let seq = self.agent_for_host(&req.agent).and_then(|a| {
                a.transcript
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .find_permission_seq(&req.id)
            });
            self.emit_permission_resolution(
                &req,
                seq,
                PermissionDecision::Deny,
                Some("interrupted".to_string()),
            );
        }
    }

    /// Emit `PermissionResolved` and swap the transcript `Permission` cell for
    /// the outcome notice at `item_seq` (`None` skips the cell — e.g. the tail
    /// rolled over). Shared by `SessionHost::request_permission` after its wait
    /// and by `cancel_permissions_for`, so a cancelled request lands exactly
    /// like an answered one.
    pub fn emit_permission_resolution(
        &self,
        req: &PermissionRequest,
        item_seq: Option<u64>,
        decision: PermissionDecision,
        reason: Option<String>,
    ) {
        self.events
            .emit(pled_harness_types::Event::PermissionResolved {
                permission: req.id.clone(),
                decision,
                reason: reason.clone(),
            });
        self.emit_session_status();
        let Some(seq) = item_seq else {
            return;
        };
        let (level, text) = match decision {
            PermissionDecision::AllowOnce => (
                pled_harness_types::ToastLevel::Info,
                "Permission allowed".to_string(),
            ),
            PermissionDecision::AllowSession => (
                pled_harness_types::ToastLevel::Info,
                "Permission allowed for session".to_string(),
            ),
            PermissionDecision::AllowProject => (
                pled_harness_types::ToastLevel::Info,
                match &req.project_rule {
                    Some(rule) => format!("Permission allowed for this project: {rule}"),
                    None => "Permission allowed".to_string(),
                },
            ),
            PermissionDecision::Deny => (
                pled_harness_types::ToastLevel::Warn,
                match &reason {
                    Some(reason) => format!("Permission denied: {reason}"),
                    None => "Permission denied".to_string(),
                },
            ),
        };
        let notice_item = pled_harness_types::TranscriptItem {
            seq,
            agent: req.agent.clone(),
            ts_ms: pled_harness_types::time::now_ms(),
            kind: pled_harness_types::TranscriptKind::Notice { level, text },
        };
        if let Some(agent) = self.agent_for_host(&req.agent) {
            agent
                .transcript
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .upsert(notice_item.clone());
        }
        self.events
            .emit(pled_harness_types::Event::ItemUpdated(notice_item));
    }

    pub fn resolve_permission(
        &self,
        id: &PermissionId,
        decision: PermissionDecision,
        reason: Option<String>,
    ) -> bool {
        self.permissions.resolve(id, decision, reason)
    }

    /// A notice line in `agent`'s transcript, live to every client.
    pub(crate) fn emit_notice(
        &self,
        agent: &Agent,
        level: pled_harness_types::ToastLevel,
        text: String,
    ) {
        let mut transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
        let item = pled_harness_types::TranscriptItem {
            seq: transcript.next_seq(),
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: pled_harness_types::TranscriptKind::Notice { level, text },
        };
        transcript.upsert(item.clone());
        drop(transcript);
        self.events.emit(pled_harness_types::Event::ItemAdded(item));
    }
}
