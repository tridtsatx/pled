//! Track main and subagent turns and determine when the prompt has finished.

use super::*;

impl RunState {
    pub(super) fn observe_agent(&mut self, info: &AgentInfo) {
        if info.id.is_main() {
            return;
        }
        if info.status.is_live() {
            self.subagents.entry(info.id.clone()).or_default();
        } else if info.status == AgentStatus::Failed {
            self.subagents.remove(&info.id);
            self.redrive_expected = true;
            self.refresh_redrive();
        }
    }

    pub(super) fn observe_snapshot_agents(&mut self, agents: &[AgentInfo]) {
        let live = agents
            .iter()
            .filter(|info| !info.id.is_main() && info.status.is_live())
            .map(|info| info.id.clone())
            .collect::<HashSet<_>>();
        for info in agents {
            if !info.id.is_main()
                && matches!(info.status, AgentStatus::Finished | AgentStatus::Failed)
            {
                self.redrive_expected = true;
            }
        }
        self.subagents.retain(|id, _| live.contains(id));
        for id in live {
            self.subagents.entry(id).or_default();
        }
        self.refresh_redrive();
    }

    pub(super) fn observe_turn_started(&mut self, agent: &AgentId, turn: &TurnId) -> bool {
        if !agent.is_main() {
            self.subagents.insert(
                agent.clone(),
                SubagentFence {
                    turn: Some(turn.clone()),
                },
            );
            return true;
        }
        let relevant = turn == &self.admission_turn
            || self.active_turn.as_ref() == Some(turn)
            || self.terminal_turn.is_some()
            || self.redrive_pending;
        if !relevant {
            return false;
        }
        self.active_turn = Some(turn.clone());
        self.terminal_turn = None;
        self.terminal_stop = None;
        self.main_turn_active = true;
        self.subagent_blocked_terminal = false;
        self.redrive_pending = false;
        self.redrive_expected = false;
        true
    }

    pub(super) fn observe_turn_ended(
        &mut self,
        agent: &AgentId,
        turn: &TurnId,
        stop: &TurnStop,
    ) -> bool {
        if agent.is_main() {
            if self.active_turn.as_ref() != Some(turn) {
                return false;
            }
            self.main_turn_active = false;
            self.terminal_turn = Some(turn.clone());
            self.terminal_stop = Some(stop.clone());
            if !self.subagents.is_empty() {
                self.subagent_blocked_terminal = true;
                self.redrive_pending = true;
            }
            return true;
        }
        if self
            .subagents
            .get(agent)
            .and_then(|subagent| subagent.turn.as_ref())
            .is_some_and(|current| current != turn)
        {
            return false;
        }
        self.subagents.remove(agent);
        if matches!(stop, TurnStop::Completed | TurnStop::Failed { .. }) {
            self.redrive_expected = true;
        }
        self.refresh_redrive();
        true
    }

    pub(super) fn observe_snapshot_turn(&mut self, snapshot: &SessionSnapshot) {
        if snapshot.turn_active {
            if let Some(active) = &snapshot.active_turn
                && (active == &self.admission_turn
                    || self.active_turn.as_ref() == Some(active)
                    || self.terminal_turn.is_some()
                    || self.redrive_pending)
            {
                self.active_turn = Some(active.clone());
                self.terminal_turn = None;
                self.terminal_stop = None;
                self.main_turn_active = true;
                self.subagent_blocked_terminal = false;
                self.redrive_pending = false;
                self.redrive_expected = false;
            } else {
                self.main_turn_active = true;
            }
            return;
        }
        self.main_turn_active = false;
        if let Some(terminal) = &snapshot.terminal_turn
            && (terminal == &self.admission_turn || self.active_turn.as_ref() == Some(terminal))
        {
            self.active_turn = Some(terminal.clone());
            self.terminal_turn = Some(terminal.clone());
        }
    }

    fn refresh_redrive(&mut self) {
        if self.main_turn_active {
            self.redrive_pending = false;
        } else if self.terminal_turn.is_some() {
            self.redrive_pending = if self.subagents.is_empty() {
                self.subagent_blocked_terminal && self.redrive_expected
            } else {
                true
            };
        }
    }

    pub(super) fn current_stop(&self) -> Option<TurnStop> {
        if !self.prompt_submitted || self.main_turn_active || self.terminal_turn.is_none() {
            return None;
        }
        let stop = self.terminal_stop.as_ref()?;
        if !matches!(stop, TurnStop::Completed) {
            return Some(stop.clone());
        }
        (!self.redrive_pending && self.subagents.is_empty() && self.pending_permissions.is_empty())
            .then(|| stop.clone())
    }

    pub(super) fn mark_prompt_submitted(&mut self) {
        self.prompt_submitted = true;
    }

    pub(super) fn snapshot_stop(&mut self, snapshot: &SessionSnapshot) -> Option<TurnStop> {
        if !self.prompt_submitted {
            return None;
        }
        self.observe_snapshot_turn(snapshot);
        let main = snapshot.agents.iter().find(|agent| agent.id.is_main());
        if self.main_turn_active || main.is_some_and(|agent| agent.status.is_active()) {
            return None;
        }
        if self.terminal_turn.is_none()
            || snapshot
                .terminal_turn
                .as_ref()
                .is_some_and(|terminal| self.terminal_turn.as_ref() != Some(terminal))
        {
            return None;
        }
        self.terminal_stop = Some(
            if snapshot.terminal_error.is_some()
                || main.is_some_and(|agent| {
                    agent.status == AgentStatus::Failed
                        || agent.error.is_some()
                        || agent.activity.as_deref() == Some("failed")
                })
            {
                TurnStop::Failed {
                    message: snapshot
                        .terminal_error
                        .clone()
                        .or_else(|| {
                            main.and_then(|agent| {
                                agent.error.clone().or_else(|| {
                                    (agent.activity.as_deref() == Some("failed"))
                                        .then(|| t!("cli-run-main-agent-failed"))
                                })
                            })
                        })
                        .unwrap_or_else(|| t!("cli-run-main-agent-failed")),
                }
            } else if main.is_some_and(|agent| agent.status == AgentStatus::Stopped) {
                TurnStop::Interrupted
            } else if let Some(message) = snapshot_failure(snapshot) {
                TurnStop::Failed { message }
            } else {
                self.terminal_stop.clone().unwrap_or(TurnStop::Completed)
            },
        );
        self.refresh_redrive();
        self.current_stop()
    }
}

fn snapshot_failure(snapshot: &SessionSnapshot) -> Option<String> {
    snapshot.transcript.iter().find_map(|item| {
        if !item.agent.is_main() {
            return None;
        }
        let TranscriptKind::Notice { level, text } = &item.kind else {
            return None;
        };
        (*level == ToastLevel::Error && text.starts_with("turn failed:")).then(|| {
            text.strip_prefix("turn failed: ")
                .unwrap_or(text)
                .to_string()
        })
    })
}
