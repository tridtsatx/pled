//! Session events and daemon-wide broadcasts.

use serde::{Deserialize, Serialize};

use super::{LoginStage, ProviderAuthInfo};
use crate::ids::{AgentId, CronJobId, PermissionId, QuestionId, SessionId, TurnId};
use crate::model::ModelInfo;
use crate::question::{Question, QuestionAnswer};
use crate::schedule::{CronJob, MonitorInfo};
use crate::state::{
    AgentInfo, PermissionDecision, PermissionRequest, Plan, SessionMeta, TaskInfo, ToastLevel,
    UsageTotals,
};
use crate::stream::Usage;
use crate::transcript::TranscriptItem;

/// Danger rating a model assigns to a pending permission call. Display-only:
/// it colors the cell in the UI and is NEVER consulted by the permission
/// gate — the decision stays with the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplainLevel {
    /// The model declined to rate, or rated the call harmless.
    None,
    Low,
    Medium,
    High,
    Catastrophic,
}

impl ExplainLevel {
    /// Parse the model's `LEVEL:` line value; anything unrecognized is `None`
    /// (the UI shows no badge rather than a wrong one).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "catastrophic" => Some(Self::Catastrophic),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TurnStop {
    Completed,
    Interrupted,
    Failed { message: String },
}

/// The state a session's slot badge should show. The daemon reports
/// transitions on the daemon-wide stream so a client attached to a different
/// session can still paint the slot. Priority when several apply at once:
/// `NeedsInput` > `Working` > `Done` > `Idle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatusKind {
    /// Nothing pending, nothing running — the client's resting color.
    Idle,
    /// A turn or a live subagent is running.
    Working,
    /// A permission request or a model question is waiting for the user.
    NeedsInput,
    /// A turn ended while the session was not being viewed. The badge stays
    /// until the user looks at the slot; the daemon only reports the
    /// transition, "viewed" is the client's call.
    Done,
}

/// Subscription quota window reported by a loop transport CLI (e.g. Claude
/// Code `five_hour` / `seven_day` utilization).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RateWindowInfo {
    /// `five_hour` | `seven_day` | the CLI's own label.
    pub id: String,
    /// Utilization ratio in `0.0..=1.0`.
    pub utilization: f64,
    /// Unix timestamp in seconds when the window resets, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    SessionUpdated(SessionMeta),
    TurnStarted {
        agent: AgentId,
        turn: TurnId,
    },
    TurnEnded {
        agent: AgentId,
        turn: TurnId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<Usage>,
        stop: TurnStop,
    },
    ItemAdded(TranscriptItem),
    /// Same `seq` as an earlier `ItemAdded`; replaces it wholesale.
    ItemUpdated(TranscriptItem),
    /// Coalesced assistant text for the item `item_seq` of `agent`.
    TextDelta {
        agent: AgentId,
        item_seq: u64,
        text: String,
    },
    ReasoningDelta {
        agent: AgentId,
        item_seq: u64,
        text: String,
    },
    PermissionRequested(PermissionRequest),
    PermissionResolved {
        permission: PermissionId,
        decision: PermissionDecision,
        /// Why a `Deny` landed when it was not a plain user refusal (policy
        /// reason, `zdr_blocked: …`, `interrupted`, or a client note).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The detached explanation requested by `Request::ExplainPermission`
    /// landed. `level` is display-only — it never feeds the permission gate;
    /// `None` means the model's rating was missing or unparseable. `text`
    /// carries the explanation, or an honest `explain failed: …`/`explain
    /// unavailable …` note so the client never waits forever.
    PermissionExplained {
        permission: PermissionId,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<ExplainLevel>,
    },
    PlanUpdated(Plan),
    AgentAdded(AgentInfo),
    AgentUpdated(AgentInfo),
    TaskAdded(TaskInfo),
    TaskUpdated(TaskInfo),
    UsageUpdated(UsageTotals),
    Toast {
        level: ToastLevel,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    DaemonShuttingDown,
    /// Plugin asked for a toast (`pled.toast`).
    PluginToast {
        plugin: String,
        text: String,
    },
    /// Plugin status text shown in the footer (`pled.status`); empty clears it.
    PluginStatus {
        plugin: String,
        text: String,
    },
    /// The model asked the user something and its turn is waiting.
    QuestionAsked(Question),
    /// The question was answered or dismissed; clients drop their picker.
    QuestionResolved {
        question: QuestionId,
        answer: QuestionAnswer,
    },
    /// A cron job was added, edited, enabled/disabled or fired.
    CronUpdated(CronJob),
    CronRemoved(CronJobId),
    /// A monitor started, checked, fired or stopped.
    MonitorUpdated(MonitorInfo),
    /// One step of a running login flow.
    LoginProgress {
        provider: String,
        stage: LoginStage,
    },
    /// Credentials of a provider changed (login, logout, account switch).
    AuthUpdated(ProviderAuthInfo),
    /// Connection-level, never stored and sent with `seq` 0: the daemon dropped events
    /// for this client (broadcast lag or a full writer queue). The client must call
    /// `GetSnapshot` and ignore later events with `seq <= snapshot.seq`.
    Resync {
        #[serde(default)]
        reason: String,
    },
    /// The model catalog changed — a refresh landed. Carries the full list,
    /// so clients replace their copy wholesale like a `Reply::Models` fold.
    ModelsUpdated {
        models: Vec<ModelInfo>,
    },
    /// A session's slot-badge status changed. Emitted on the daemon-wide
    /// stream only — never on the session's own seq space — so a client
    /// attached to another session still sees the transition without
    /// subscribing to that session's events.
    SessionStatus {
        session: SessionId,
        status: SessionStatusKind,
    },
    /// Output a running foreground tool call has produced, on whole lines.
    ///
    /// The cell grows as the process writes instead of appearing all at once
    /// when it exits. `item_seq` is the transcript cell, so the client appends to
    /// exactly the row the call is drawing into.
    ToolOutput {
        agent: AgentId,
        item_seq: u64,
        text: String,
    },
    /// The session's notice lock moved: the switch flipped, or the parked
    /// backlog changed size. Fired on transitions only — a twenty-notice
    /// backlog costs two events, not twenty — so a client can render the badge
    /// from the wire without polling for it.
    NoticeLockChanged {
        session: SessionId,
        locked: bool,
        /// Injections parked across the session's resident agents.
        held: usize,
        /// Injections a cap refused since the daemon started.
        dropped: u64,
    },
    /// The conversation was reset in place (`Request::ClearContext`): the
    /// transcript, plan, subagents and finished tasks are gone (running tasks
    /// stay) and the context meter is back at zero. Clients drop everything
    /// they drew from them, the touched-files list included.
    ContextCleared,
    /// `agent`'s model request is waiting (retry backoff, provider queue), or
    /// stopped waiting (`None`). Transient and never stored: a client that
    /// attaches mid-wait just sees the turn thinking.
    ProviderWait {
        agent: AgentId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait: Option<crate::stream::ProviderWait>,
    },
    /// Subscription rate-limit window update for `provider`: reported by a loop
    /// transport CLI, parsed from a response's headers (ChatGPT/Codex) or fetched
    /// from the provider's usage endpoint (OpenCode Go).
    TransportRateLimit {
        provider: String,
        windows: Vec<RateWindowInfo>,
    },
    /// One finished model request of `agent`: real output tokens and the
    /// streaming time from its first output token to the stream's end (the
    /// time to first token excluded). Clients derive tokens/second from it.
    RequestThroughput {
        agent: AgentId,
        output_tokens: u64,
        stream_ms: u64,
    },
    /// A loop transport stopped an idle CLI subprocess to stay within its live
    /// process cap; the session resumes transparently on its next turn. Global.
    TransportEvicted {
        provider: String,
        cap: usize,
    },
    /// The network autotune changed: a resolver measurement finished, lookups
    /// fell back to the system resolver, or a host was switched to HTTP/1.1. Global.
    NetworkStatus(Box<crate::network::NetworkStatus>),
    /// The remote-control link or the device list changed: the relay connection
    /// came up or dropped, a device paired, connected, left, was renamed or revoked,
    /// or the pairing offer opened, closed or expired. Global. Carries no secret.
    RemoteStatus(Box<crate::remote::RemoteStatus>),
    /// A release check or an install started or finished. Global.
    UpdateStatus(Box<crate::update::UpdateStatus>),
    /// The session's sandbox changed: resolved at open, re-resolved at a turn's
    /// start after a settings or project-file change, or a consent decision.
    SandboxStatus(Box<crate::sandbox_status::SandboxStatus>),
    /// Project-specific update on the watching connection, independent of session sequence.
    MemoryStatus(Box<crate::memory_status::MemoryStatus>),
}

impl Event {
    pub fn is_lossy_delta(&self) -> bool {
        matches!(self, Event::TextDelta { .. } | Event::ReasoningDelta { .. })
    }

    pub fn is_global(&self) -> bool {
        matches!(
            self,
            Event::LoginProgress { .. }
                | Event::AuthUpdated(_)
                | Event::SessionStatus { .. }
                | Event::TransportEvicted { .. }
                | Event::NetworkStatus(_)
                | Event::RemoteStatus(_)
                | Event::UpdateStatus(_)
                | Event::MemoryStatus(_)
        )
    }
}
