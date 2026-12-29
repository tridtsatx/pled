//! Daemon replies, including runtime statistics and tool inspection results.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    AgentCursor, BulkSessionFailure, BulkSessionOp, MarketplacePluginInfo, McpServerInfo,
    PluginCommandOutcome, PluginInfo, ProviderAuthInfo, SessionCursor, SessionSearchHit,
    SessionSnapshot, SkillInfo,
};
use crate::fusion::FusionRefusal;
use crate::ids::{AgentId, CallId, SessionId, TaskId};
use crate::images::ImageRef;
use crate::model::ModelInfo;
use crate::path_read::{PathPage, PathStat};
use crate::schedule::{CronJob, MonitorInfo};
use crate::state::{AgentInfo, SessionMeta};
use crate::transcript::TranscriptItem;

/// Work a daemon exit would destroy, summed over its sessions (`Reply::Busy`):
/// running turns (main or subagent), running tasks, live monitors. Cron jobs are
/// not counted — they are stored and come back with the daemon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningWork {
    /// Sessions holding any of it.
    pub sessions: u32,
    pub turns: u32,
    pub tasks: u32,
    pub monitors: u32,
}

impl RunningWork {
    pub fn is_none(&self) -> bool {
        self.sessions == 0
    }
}

/// `2 turns, 1 monitor running`; `nothing running` when empty.
impl std::fmt::Display for RunningWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts: Vec<String> = [
            (self.turns, "turn"),
            (self.tasks, "task"),
            (self.monitors, "monitor"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, noun)| match count {
            1 => format!("1 {noun}"),
            n => format!("{n} {noun}s"),
        })
        .collect();
        if parts.is_empty() {
            return f.write_str("nothing running");
        }
        write!(f, "{} running", parts.join(", "))
    }
}

/// The payload of `Reply::RuntimeStats`: what the core holds, and what the
/// provider governors are doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RuntimeStatsReply {
    pub core: crate::metrics::RuntimeStats,
    pub providers: crate::metrics::ProviderStats,
}

/// Answer to `Request::GetToolCall`: durable args/result/images/patches.
/// Caps mirror the daemon store: bounded text, explicit truncation flags.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolFilePatch {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    pub before_hash: String,
    pub after_hash: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub binary: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_bytes: Option<u64>,
}

/// Answer to `Request::ReadToolOutput`: one bounded page of a call's whole output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolOutputPage {
    pub agent: AgentId,
    pub call_id: CallId,
    /// Offset of the first byte of `text`; may sit past the requested one when that fell
    /// inside a character.
    pub offset: u64,
    /// Where the next page starts; `None` when this page ends the output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// Bytes of the whole output the daemon holds (what `offset` and `next` count in).
    pub total_bytes: u64,
    /// The task whose spooled output this page was read from; `None` when the daemon no
    /// longer holds the spool and the page is the stored result (the call's capped text,
    /// not the command's whole output).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCallDetails {
    pub agent: AgentId,
    pub call_id: CallId,
    pub name: String,
    pub arguments: serde_json::Value,
    #[serde(default)]
    pub arguments_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default)]
    pub is_error: bool,
    #[serde(default)]
    pub result_truncated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<ToolFilePatch>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Ok,
    Error {
        message: String,
    },
    FusionRejected {
        reason: FusionRefusal,
    },
    /// An attach that would open a new session while nothing names a model
    /// (no `--model`, no `[provider].default`, no provider `default_model`).
    /// Clients can offer sign-in and model selection instead of failing.
    NoModel,
    /// `Shutdown{force:false}` / `ShutdownIfIdle` on a daemon with running work:
    /// the first exits once it is done, the second did nothing.
    Busy(RunningWork),
    Hello {
        daemon_version: String,
        protocol: u32,
        pid: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_name: Option<String>,
    },
    Attached(SessionSnapshot),
    Snapshot(SessionSnapshot),
    /// One bounded `GetAgents` page, without main. `next` is absent on the last page.
    Agents {
        agents: Vec<AgentInfo>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<AgentCursor>,
    },
    TurnDetached {
        agent: AgentId,
    },
    History {
        agent: AgentId,
        items: Vec<TranscriptItem>,
        has_more: bool,
    },
    TaskOutput {
        task: TaskId,
        lines: Vec<String>,
        total_lines: u64,
    },
    /// One `ListSessions` page. `cwd` and `before` echo the request, so a
    /// client files the page under the list it asked for; `next` is the
    /// cursor of the page after it, `None` on the last one.
    Sessions {
        sessions: Vec<SessionMeta>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<SessionCursor>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<SessionCursor>,
    },
    SessionDeleted {
        session: SessionId,
    },
    /// `ArchiveSession` done: the session as stored.
    SessionArchived {
        meta: SessionMeta,
    },
    /// `PinSession` done: the session as stored.
    SessionPinned {
        meta: SessionMeta,
    },
    /// `BulkSessions` done: the sessions the operation went through for, and the ones it
    /// refused, each with the daemon's reason.
    SessionsBulk {
        op: BulkSessionOp,
        done: Vec<SessionId>,
        failed: Vec<BulkSessionFailure>,
    },
    /// The reading behind the context view. Boxed: up to
    /// [`crate::context_breakdown::MAX_CONTEXT_ITEMS`] items must not widen every other reply.
    ContextBreakdown {
        breakdown: Box<crate::context_breakdown::ContextBreakdown>,
    },
    /// `PruneContext` done: results replaced by stubs and the estimated tokens that freed.
    ContextPruned {
        items: u32,
        tokens: u32,
    },
    /// The session as stored after a `RenameSession`.
    SessionRenamed {
        meta: SessionMeta,
    },
    /// The newly created session header after a `CloneSession`.
    SessionCloned {
        meta: SessionMeta,
    },
    /// `SearchSessions` hits; `query` and `cwd` echo the request so a client
    /// that kept typing drops an answer to an older query. Every search is
    /// answered with this reply, a failed one too: `failed` says why the hits
    /// are missing (the search ran out of its time budget, or the store
    /// failed), so a client waiting on its one search in flight never hangs.
    SessionSearch {
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
        hits: Vec<SessionSearchHit>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failed: Option<String>,
    },
    Models {
        models: Vec<ModelInfo>,
    },
    Pong,
    /// Boxed: the reading is two large structs, and inlining them would make
    /// every other `Reply` variant carry that size on every reply.
    RuntimeStats {
        stats: Box<RuntimeStatsReply>,
    },
    McpServers {
        servers: Vec<McpServerInfo>,
    },
    McpPrompt {
        text: String,
    },
    /// Answer to `Request::McpCli`.
    McpCli(crate::mcp_cli::McpCliReply),
    Plugins {
        plugins: Vec<PluginInfo>,
    },
    PluginCommand(PluginCommandOutcome),
    /// At most [`super::SKILLS_MAX_LISTED`] skills by name, and the load warnings
    /// (at most [`super::SKILL_WARNINGS_MAX`]).
    Skills {
        skills: Vec<SkillInfo>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<String>,
    },
    /// Answer to every marketplace request.
    MarketplacePlugins {
        plugins: Vec<MarketplacePluginInfo>,
        /// True when the listing came from a cached copy past its TTL because
        /// the fetch failed, so the client can say so.
        #[serde(default)]
        stale: bool,
    },
    /// Answer to `ListCronJobs` and to every mutating cron request.
    CronJobs {
        jobs: Vec<CronJob>,
    },
    /// Answer to `ListMonitors` and to `StopMonitor`.
    Monitors {
        monitors: Vec<MonitorInfo>,
    },
    AuthStatus {
        providers: Vec<ProviderAuthInfo>,
    },
    /// Answer to `DebugStats`: a JSON object, see `pled_harness_core::Core::debug_stats`.
    DebugStats(serde_json::Value),
    /// Answer to `Request::GetToolCall`: durable args/result/images/patches.
    ToolCallDetails {
        details: ToolCallDetails,
    },
    /// Answer to `Request::ReadToolOutput`.
    ToolOutputPage {
        page: ToolOutputPage,
    },
    /// Answer to `Request::StatPaths`: the existing, served paths among those asked.
    PathStats {
        stats: Vec<PathStat>,
    },
    /// Answer to `Request::ReadPath`.
    PathPage(Box<PathPage>),
    /// Answer to `Request::UploadChunk`.
    Upload(crate::files::UploadProgress),
    /// Answer to `Request::NetworkStatus` and `Request::NetworkRetest`.
    NetworkStatus(Box<crate::network::NetworkStatus>),
    /// Answer to `Request::RemoteStatus`, `RemoteCancelPairing`, `RemoteRenameDevice`
    /// and `RemoteRevokeDevice`: the state after the change.
    RemoteStatus(Box<crate::remote::RemoteStatus>),
    /// Answer to `Request::RemoteStartPairing` and `Request::RemoteStartLocalPairing`.
    RemotePairing(Box<crate::remote::RemotePairing>),
    /// Answer to `Request::UpdateStatus`, `UpdateCheck` and `UpdateInstall`.
    UpdateStatus(Box<crate::update::UpdateStatus>),
    /// Answer to every `Request::Telemetry*`: the state after the change.
    TelemetryStatus(Box<crate::telemetry::TelemetryStatus>),
    /// Answer to `Request::PreviewBugReport`: exact JSON payload and privacy audit result.
    BugReportPreview(Box<crate::reports::BugReportPreview>),
    /// Answer to `Request::SubmitBugReport` and `Request::SubmitFeedback`.
    ReportSubmitted {
        id: String,
    },
    /// Answer to `Request::DiskUsage`, `DiskClearCache` and `DiskDeleteOldLogs`.
    DiskUsage(Box<crate::disk::DiskUsage>),
    /// Answer to `Request::ResetCredits`.
    ResetCredits(Box<crate::reset_credits::ResetCredits>),
    /// Answer to `Request::RedeemResetCredit`.
    ResetRedeemed(Box<crate::reset_credits::ResetRedeemed>),
    /// Answer to `Request::VoiceStart`.
    VoiceStarted {
        stream_id: String,
        mode: super::VoiceStreamMode,
        model: String,
        sample_rate: u32,
    },
    /// Answer to `Request::VoiceFinish`.
    VoiceFinished {
        stream_id: String,
        text: String,
        model: String,
    },
    /// Answer to `Request::GetUsageOverview`.
    UsageOverview(Box<crate::usage_overview::UsageOverview>),
    /// Answer to `Request::GenerateMedia`.
    MediaGenerated(Box<crate::media::MediaGenResult>),
    /// Answer to `Request::ListMemories`.
    Memories {
        entries: Vec<crate::admin::MemoryEntryWire>,
    },
    /// Answer to `Request::SaveMemory` and `Request::SetMemoryPinned`.
    MemorySaved(Box<crate::admin::MemoryEntryWire>),
    /// Answer to `Request::ListPermissionRules` and `Request::MutatePermissionRule`.
    PermissionRules {
        rules: Vec<crate::admin::PermissionRuleWire>,
    },
}
