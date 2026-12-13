//! Session listing, bulk operations and reconnect snapshots.

use serde::{Deserialize, Serialize};

use super::{
    SNAPSHOT_MAX_AGENTS, SNAPSHOT_MAX_PENDING_PERMISSIONS, SNAPSHOT_MAX_TASKS,
    SNAPSHOT_MAX_TRANSCRIPT,
};
use crate::ids::{AgentId, SessionId, TurnId};
use crate::question::Question;
use crate::schedule::{CronJob, MonitorInfo};
use crate::state::{
    AgentInfo, LimitError, PermissionRequest, Plan, SessionMeta, TaskInfo, UsageTotals, check_count,
};
use crate::transcript::TranscriptItem;

/// What a `BulkSessions` request does to every session it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulkSessionOp {
    Archive,
    Delete,
}

/// One session a `BulkSessions` request could not process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkSessionFailure {
    pub session: SessionId,
    pub message: String,
}

/// Keyset position in the session list's `(updated_at DESC, id ASC)` order:
/// the last session of a page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCursor {
    pub updated_at_ms: u64,
    pub id: SessionId,
}

/// One session a `SearchSessions` found: the session and an excerpt of its
/// best-matching message, each match between [`super::SNIPPET_MATCH_START`] and
/// [`super::SNIPPET_MATCH_END`], at most [`super::SESSION_SNIPPET_MAX_CHARS`] on one line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionSearchHit {
    pub meta: SessionMeta,
    pub snippet: String,
}

/// Last subagent returned in `(live DESC, id DESC)` order. Use the live
/// class from the page even if the agent's status changes before `GetAgents`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCursor {
    pub live: bool,
    pub id: AgentId,
}

/// Everything a client needs to render a session from scratch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub meta: SessionMeta,
    /// First page: main, then live subagents, then nonlive ones, descending
    /// by id within each class. Even the live group can span pages.
    pub agents: Vec<AgentInfo>,
    /// Continue with `GetAgents` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_agent: Option<AgentCursor>,
    pub plan: Plan,
    pub tasks: Vec<TaskInfo>,
    pub usage: UsageTotals,
    /// Tail of the main agent's transcript.
    pub transcript: Vec<TranscriptItem>,
    pub has_more_history: bool,
    pub pending_permissions: Vec<PermissionRequest>,
    /// Questions the model is waiting on, so a reconnecting client can answer them.
    #[serde(default)]
    pub pending_questions: Vec<Question>,
    pub turn_active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_turn: Option<TurnId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_turn: Option<TurnId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_error: Option<String>,
    /// Cron jobs of this session, with `next_run_ms` already computed.
    #[serde(default)]
    pub cron_jobs: Vec<CronJob>,
    /// Live and terminal monitors of this session (in memory only).
    #[serde(default)]
    pub monitors: Vec<MonitorInfo>,
    /// The project instructions the session's prompt holds and the ones left out.
    #[serde(default)]
    pub instructions: crate::instructions::InstructionsInfo,
    /// Last event seq included in this snapshot; later events carry larger seqs.
    pub seq: u64,
}

impl SessionSnapshot {
    /// Whether the snapshot fits the caps the wire contract sets, collections
    /// first and then every entry they hold. A snapshot is what a reconnecting
    /// client rebuilds a whole session from, so its size is a rendering cost the
    /// sender has to bound, not something the receiver discovers later.
    pub fn validate(&self) -> Result<(), LimitError> {
        check_count("snapshot agents", self.agents.len(), SNAPSHOT_MAX_AGENTS)?;
        check_count("snapshot tasks", self.tasks.len(), SNAPSHOT_MAX_TASKS)?;
        check_count(
            "snapshot transcript",
            self.transcript.len(),
            SNAPSHOT_MAX_TRANSCRIPT,
        )?;
        check_count(
            "snapshot permissions",
            self.pending_permissions.len(),
            SNAPSHOT_MAX_PENDING_PERMISSIONS,
        )?;
        check_count(
            "snapshot cron jobs",
            self.cron_jobs.len(),
            crate::schedule::MAX_CRON_JOBS,
        )?;
        check_count(
            "snapshot monitors",
            self.monitors.len(),
            crate::schedule::MAX_MONITORS,
        )?;
        self.meta.validate()?;
        self.plan.validate()?;
        if let Some(cursor) = &self.next_agent {
            cursor.validate()?;
        }
        for agent in &self.agents {
            agent.validate()?;
        }
        for task in &self.tasks {
            task.validate()?;
        }
        for permission in &self.pending_permissions {
            permission.validate()?;
        }
        for job in &self.cron_jobs {
            job.validate()?;
        }
        for monitor in &self.monitors {
            monitor.validate()?;
        }
        self.instructions.validate()?;
        Ok(())
    }
}
