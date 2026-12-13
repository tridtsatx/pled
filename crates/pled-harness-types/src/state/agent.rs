//! Agent identity, lifecycle and status cards.

use serde::{Deserialize, Serialize};

use super::limits::{
    ID_MAX_CHARS, LimitError, NAME_MAX_CHARS, SUMMARY_MAX_CHARS, TITLE_MAX_CHARS, check_chars,
    check_route,
};
use crate::ids::AgentId;
use crate::model::{Effort, ModelRoute};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Main,
    Sub,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Idle,
    Thinking,
    RunningTool,
    WaitingApproval,
    /// A subagent blocked in `ask_parent` until the orchestrator answers.
    /// `waiting_orchestrator` is the name a pre-merge branch build wrote.
    #[serde(alias = "waiting_orchestrator")]
    WaitingParent,
    Finished,
    Failed,
    Stopped,
}

impl AgentStatus {
    pub fn is_live(self) -> bool {
        matches!(
            self,
            AgentStatus::Idle
                | AgentStatus::Thinking
                | AgentStatus::RunningTool
                | AgentStatus::WaitingApproval
                | AgentStatus::WaitingParent
        )
    }

    /// Working right now (not idle, not terminal).
    pub fn is_active(self) -> bool {
        matches!(
            self,
            AgentStatus::Thinking
                | AgentStatus::RunningTool
                | AgentStatus::WaitingApproval
                | AgentStatus::WaitingParent
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: AgentId,
    pub name: String,
    pub kind: AgentKind,
    pub status: AgentStatus,
    /// Last tool call or state text shown on the agent card (`Reading foo.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    pub started_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub model: ModelRoute,
    pub effort: Effort,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<AgentId>,
    /// Final answer preview once finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl AgentInfo {
    pub fn duration_ms(&self, now_ms: u64) -> u64 {
        self.finished_at_ms
            .unwrap_or(now_ms)
            .saturating_sub(self.started_at_ms)
    }

    /// Whether the agent card is within the caps of the session DTOs.
    pub fn validate(&self) -> Result<(), LimitError> {
        check_chars("agent id", self.id.as_str(), ID_MAX_CHARS)?;
        check_chars("agent name", &self.name, NAME_MAX_CHARS)?;
        check_chars(
            "agent activity",
            self.activity.as_deref().unwrap_or(""),
            TITLE_MAX_CHARS,
        )?;
        check_chars(
            "agent summary",
            self.summary.as_deref().unwrap_or(""),
            SUMMARY_MAX_CHARS,
        )?;
        check_chars(
            "agent error",
            self.error.as_deref().unwrap_or(""),
            SUMMARY_MAX_CHARS,
        )?;
        check_route(&self.model)
    }
}
