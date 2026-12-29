//! Row types, filters, and query functions for `Store`.

use std::path::PathBuf;

use pled_harness_types::{AgentId, ClientId, Message, SessionId, SessionMeta, TaskId, TurnId};

pub(crate) mod clear;
pub(crate) mod clone;
pub(crate) mod cron;
pub(crate) mod message;
pub(crate) mod provider_usage;
pub(crate) mod search;
pub(crate) mod session;
pub(crate) mod state;
pub(crate) mod tool_inspection;
pub use clear::clear_context;
pub use clone::clone_session;
pub use cron::{delete_cron_job, list_cron_jobs, sessions_with_enabled_cron, upsert_cron_job};
pub use message::{
    DEFAULT_ADMISSION_PAGE, DEFAULT_MESSAGE_PAGE, TERMINAL_ERROR_MAX_CHARS, append_message,
    append_user_message, append_user_message_with_turn, cancelled_message_seqs,
    get_message_admission, load_message_admissions, load_message_admissions_for_session,
    load_message_admissions_page, load_messages, load_messages_after, load_messages_before,
    load_unresolved_message_admissions, mark_message_admission_running,
    mark_message_admission_terminal, max_message_seq, search, update_message_json,
};
pub use provider_usage::{
    LocalProviderRollup, LocalUsageBreakdown, RouteUsageBucket, usage_breakdown,
    usage_breakdown_since, usage_period_since_ms, usage_rollup_since,
};
pub use search::search_sessions;
pub use session::{
    DEFAULT_SESSION_PAGE, PinOutcome, admit_attach, admit_task, delete_session,
    get_attach_admission, get_session, get_task_admission, get_task_admission_by_task,
    list_sessions, list_sessions_page, set_generated_title, set_session_archived,
    set_session_branch, set_session_pinned, upsert_session,
};
pub use state::{CompactionRecord, SessionUnbilledRoute, SpawnHistory, UsageEntry};
pub use state::{
    add_usage, add_usage_for_turn, agent_restore, create_agent_with_history, detach_agent,
    list_agents, list_tasks, load_compaction, load_plan, reassign_task_owner, record_compaction,
    rollback_detach, save_compaction, save_plan, set_agent_external_session, set_agent_stopped_by,
    upsert_agent, upsert_task, upsert_task_checked, usage_totals,
};
pub use tool_inspection::ToolInspectionRecord;

/// Persisted loop-transport external session reference for one agent.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExternalSessionRef {
    pub transport: String,
    pub external_id: String,
    /// Deferred native fork: on first open of this agent, call `SessionSpec::fork_from`
    /// with this parent external id instead of `resume`, then persist the new child id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_fork: Option<String>,
}

impl ExternalSessionRef {
    pub fn new(transport: impl Into<String>, external_id: impl Into<String>) -> Self {
        Self {
            transport: transport.into(),
            external_id: external_id.into(),
            pending_fork: None,
        }
    }

    pub fn pending_fork(
        transport: impl Into<String>,
        parent_external_id: impl Into<String>,
    ) -> Self {
        Self {
            transport: transport.into(),
            external_id: String::new(),
            pending_fork: Some(parent_external_id.into()),
        }
    }

    pub fn resume_id(&self) -> Option<&str> {
        (self.pending_fork.is_none() && !self.external_id.is_empty())
            .then_some(self.external_id.as_str())
    }

    pub fn fork_source_id(&self) -> Option<&str> {
        self.pending_fork.as_deref().filter(|s| !s.is_empty())
    }
}

/// An agent's restore state beyond its `AgentInfo` (see [`agent_restore`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentRestore {
    /// The brief it was spawned with.
    pub prompt: Option<String>,
    /// Who stopped it, as recorded (`"user"` / `"orchestrator"`).
    pub stopped_by: Option<String>,
    /// The tool names it was spawned with; `None` for an agent created
    /// without a narrowing on record (older rows, a detached turn).
    pub tools: Option<Vec<String>>,
    /// Persisted external CLI session reference when backed by a loop transport.
    pub external_session: Option<ExternalSessionRef>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionFilter {
    /// Only sessions created in this directory.
    pub cwd: Option<PathBuf>,
    pub limit: u32,
}

/// Keyset position in the `(updated_at DESC, id ASC)` session ordering — the
/// wire type itself, so a page cursor crosses the protocol unchanged.
pub use pled_harness_types::SessionCursor;

#[derive(Clone, Debug, PartialEq)]
pub struct SessionPage {
    pub sessions: Vec<SessionMeta>,
    pub next_cursor: Option<SessionCursor>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MessageRow {
    pub seq: u64,
    pub message: Message,
}

/// One bounded read of a message window, ascending by `seq`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessagePage {
    pub rows: Vec<MessageRow>,
    /// More rows exist past the returned window.
    pub has_more: bool,
}

/// Keyset position in the `(session_id, message_seq, message_id)` admission order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdmissionCursor {
    pub session: SessionId,
    pub message_seq: Option<u64>,
    pub message_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageAdmissionPage {
    pub admissions: Vec<MessageAdmission>,
    pub next_cursor: Option<AdmissionCursor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAdmissionResult {
    Appended,
    Duplicate,
    Conflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAdmissionState {
    Admitted,
    Running,
    Terminal,
}

impl MessageAdmissionState {
    pub(crate) fn from_str(value: &str) -> Result<Self, String> {
        match value {
            "admitted" => Ok(Self::Admitted),
            "running" => Ok(Self::Running),
            "terminal" => Ok(Self::Terminal),
            other => Err(format!("invalid message admission state {other:?}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageAdmission {
    pub session: SessionId,
    pub message_id: String,
    pub fingerprint: u64,
    pub agent: AgentId,
    pub message_seq: Option<u64>,
    pub state: MessageAdmissionState,
    pub turn_id: Option<TurnId>,
    pub terminal_stop: Option<String>,
    pub terminal_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachAdmission {
    pub client_id: ClientId,
    pub idempotency_key: String,
    pub session_id: SessionId,
    pub fingerprint: String,
    pub allow_create: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachAdmissionResult {
    Admitted(AttachAdmission),
    Duplicate(AttachAdmission),
    Conflict(AttachAdmission),
}

/// A task id reserved for one logical start request, so a replayed start cannot
/// spawn a second process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskAdmission {
    pub session: SessionId,
    pub idempotency_key: String,
    pub task_id: TaskId,
    pub owner: AgentId,
    pub fingerprint: String,
    pub created_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskAdmissionResult {
    Admitted(TaskAdmission),
    Duplicate(TaskAdmission),
    Conflict(TaskAdmission),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub session: SessionId,
    pub agent: AgentId,
    pub seq: u64,
    /// FTS snippet with `[` `]` around matches.
    pub snippet: String,
}
