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

    /// Queue an injection for `agent` and, when it is the idle main agent, start
    /// the turn that delivers it. A notice pushed at an idle agent would
    /// otherwise sit in the queue until some unrelated event started a turn.
    /// Subagents are never woken here: their only driver is their own turn.
    pub(crate) fn inject_and_wake(
        self: &Arc<Self>,
        agent: &Arc<Agent>,
        injection: crate::inject::Injection,
    ) {
        if self.hold_notice(agent, &injection) {
            return;
        }
        let wake = agent.id().is_main();
        agent.injections.push(injection);
        if wake && !agent.is_running() && !agent.stop_requested() && agent.may_start_own_turn() {
            crate::turn::lifecycle::request_turn(self.clone(), agent.clone());
        }
    }

    /// Park `injection` in `agent`'s notice lock when the lock is on. `true`
    /// means the caller must *not* push it to the live queue and must not start
    /// a turn for it — a turn woken by a parked notice delivers nothing and
    /// costs a whole model round trip.
    ///
    /// The badge event fires only when the count actually moved: a twenty-notice
    /// backlog must not cost twenty events.
    pub(crate) fn hold_notice(
        &self,
        agent: &Arc<Agent>,
        injection: &crate::inject::Injection,
    ) -> bool {
        let before = agent.notice_lock.held();
        if !agent.notice_lock.hold_if_locked(injection) {
            return false;
        }
        let held = agent.notice_lock.held();
        if held != before {
            self.emit_notice_lock(agent, held);
        }
        true
    }

    /// The badge numbers for `agent`'s lock, as the wire carries them. Emitted
    /// on a transition only — the flip, an arrival that moved the count, or a
    /// release that took one off — never once per drain step.
    pub(crate) fn emit_notice_lock(&self, agent: &Arc<Agent>, held: usize) {
        self.events
            .emit(pled_harness_types::Event::NoticeLockChanged {
                session: self.id.clone(),
                locked: agent.notice_lock.is_locked(),
                held,
                dropped: agent.notice_lock.dropped(),
            });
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

    /// Session-wide notice lock: while it is on, every resident agent parks the
    /// injections it would otherwise deliver. The held deques live per agent
    /// under this one switch — a per-agent lock would need an `AgentId` in the
    /// request and give the user a control they have no use for.
    ///
    /// Unlocking re-drives whatever is holding, and that re-drive is the only
    /// wake available: the toggle arrived over the wire with no push behind it,
    /// so without this the first release would wait for the next unrelated
    /// event. `true` when the switch actually moved.
    pub async fn set_notice_lock(self: &Arc<Self>, locked: bool) -> bool {
        let now = std::time::Instant::now();
        let agents: Vec<Arc<Agent>> = self
            .agents
            .read()
            .map(|agents| agents.values().cloned().collect())
            .unwrap_or_default();
        // `|=` on purpose: `any` would stop at the first agent that moved the
        // switch and leave the rest of the session locked.
        let mut changed = false;
        for agent in &agents {
            changed |= agent.notice_lock.set_locked(locked, now);
        }
        if !changed {
            return false;
        }
        let held: usize = agents.iter().map(|agent| agent.notice_lock.held()).sum();
        let dropped: u64 = agents.iter().map(|agent| agent.notice_lock.dropped()).sum();
        self.events
            .emit(pled_harness_types::Event::NoticeLockChanged {
                session: self.id.clone(),
                locked,
                held,
                dropped,
            });
        if !locked {
            for agent in &agents {
                if agent.notice_lock.held() == 0 || agent.stop_requested() {
                    continue;
                }
                // A stopped subagent is resumed, not re-driven: `request_turn`
                // refuses it, and `continue_agent` is what the user already uses
                // to bring it back.
                if !agent.id().is_main()
                    && agent.status() == pled_harness_types::AgentStatus::Stopped
                {
                    let _ = self.continue_agent(&agent.id()).await;
                } else {
                    crate::turn::lifecycle::request_turn(self.clone(), agent.clone());
                }
            }
        }
        true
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
