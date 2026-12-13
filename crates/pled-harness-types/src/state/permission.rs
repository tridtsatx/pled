//! Permission prompts, risk ratings and user decisions.

use serde::{Deserialize, Serialize};

use super::limits::{
    DETAIL_MAX_BYTES, ID_MAX_CHARS, LimitError, NAME_MAX_CHARS, TITLE_MAX_CHARS, check_bytes,
    check_chars,
};
use crate::ids::{AgentId, CallId, PermissionId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Safe,
    Low,
    Confirm,
    Catastrophic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    AllowOnce,
    AllowSession,
    /// Allow, and persist [`PermissionRequest::project_rule`] as a grant for
    /// this project. Only meaningful when the request carries a rule; the
    /// daemon treats it as `AllowOnce` otherwise.
    AllowProject,
    Deny,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub id: PermissionId,
    /// The asking agent. Serialized as `asking_agent` (alias `agent` for
    /// older payloads): inside a flattened `TranscriptItem` the outer
    /// `agent` field is authoritative and an inner `agent` key would
    /// duplicate-collide on deserialize.
    #[serde(rename = "asking_agent", alias = "agent")]
    pub agent: AgentId,
    pub agent_name: String,
    pub call_id: CallId,
    pub tool: String,
    /// One line: `Bash: cargo build --release` or `Edit: src/main.rs`.
    pub title: String,
    /// Multi-line detail: the command, or a diff preview.
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<RiskLevel>,
    pub created_at_ms: u64,
    /// The rule `PermissionDecision::AllowProject` would persist for this
    /// project (`bash:cargo clean *`, `github__get_pr`); `None` when the
    /// request cannot be granted that way, and the client should not offer it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_rule: Option<String>,
}

impl PermissionRequest {
    /// Whether the prompt is within the caps of the session DTOs. The detail is
    /// measured in bytes: it is a command or a diff on its way to the model.
    pub fn validate(&self) -> Result<(), LimitError> {
        check_chars("permission id", self.id.as_str(), ID_MAX_CHARS)?;
        check_chars("permission agent", self.agent.as_str(), ID_MAX_CHARS)?;
        check_chars("permission call id", self.call_id.as_str(), ID_MAX_CHARS)?;
        check_chars("permission agent name", &self.agent_name, NAME_MAX_CHARS)?;
        check_chars("permission tool", &self.tool, NAME_MAX_CHARS)?;
        check_chars("permission title", &self.title, TITLE_MAX_CHARS)?;
        if let Some(rule) = &self.project_rule {
            check_chars("permission project rule", rule, TITLE_MAX_CHARS)?;
        }
        check_bytes("permission detail", &self.detail, DETAIL_MAX_BYTES)
    }
}
