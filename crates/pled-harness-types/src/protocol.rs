//! Client ↔ daemon wire protocol. NDJSON: one JSON object per line.
//!
//! Client → daemon: [`Envelope`] (`id` + [`Request`]).
//! Daemon → client: [`ServerMessage`]: a [`Reply`] to an `id`, or an [`Event`] with a
//! per-session monotonic `seq`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ids::{ClientId, SessionId};
use crate::model::{Effort, ModelRoute};
use crate::state::{LimitError, Mode, check_chars};

mod catalog;
mod event;
mod reply;
mod request;
mod session;
mod validation;

pub use catalog::*;
pub use event::*;
pub use reply::*;
pub use request::{Request, VoiceStreamMode};
pub use session::*;

/// Prompt text in a `UserMessage`: a pasted file plus the images that came with
/// it. A request travels inside one NDJSON line and the line has its own bound
/// enforced where lines are read; this is the per-field one, so an oversized
/// prompt is refused by name instead of being carried and rejected downstream.
pub const PROMPT_MAX_BYTES: usize = 512 * 1024;
/// Images pasted into one `UserMessage`; each is capped by the provider layer.
pub const PROMPT_MAX_IMAGES: usize = 16;
/// Agent ids one `Subscribe` may name. The daemon keeps at most 64 of them;
/// this only bounds what a client can make it parse.
pub const SUBSCRIBE_MAX_AGENTS: usize = 1_024;
/// `message_id` the client may attach to its own prompt.
pub const MESSAGE_ID_MAX_CHARS: usize = 128;
/// `idempotency_key` of an attach request.
pub const IDEMPOTENCY_KEY_MAX_CHARS: usize = 128;
/// Note a client attaches to a `Deny`; it reaches the model verbatim.
pub const REASON_MAX_CHARS: usize = 2_000;
/// Provider, MCP server, plugin and marketplace names.
pub const PROVIDER_MAX_CHARS: usize = 64;
pub const SERVER_NAME_MAX_CHARS: usize = 120;
pub const PLUGIN_NAME_MAX_CHARS: usize = 200;
pub const MARKETPLACE_SOURCE_MAX_CHARS: usize = 500;
/// Free-text filters over a marketplace listing.
pub const QUERY_MAX_CHARS: usize = 200;
/// Tool arguments of a plugin command and of an MCP prompt, summed.
pub const ARGS_MAX_BYTES: usize = 64 * 1024;
/// Page sizes a client may ask for. `0` keeps each store caller's own default.
pub const MAX_HISTORY_PAGE: u32 = 1_000;
pub const MAX_SESSION_PAGE: u32 = 1_000;
/// Sessions one `BulkSessions` request may name.
pub const MAX_BULK_SESSIONS: usize = 200;
/// Sessions that may be pinned at once. The first page of `ListSessions` always carries
/// every pinned session, so the count bounds that page.
pub const MAX_PINNED_SESSIONS: usize = 50;
/// Sessions one `SearchSessions` reply may carry.
pub const MAX_SESSION_SEARCH_HITS: u32 = 50;
/// Chars of one session-search excerpt (`SessionSearchHit::snippet`).
pub const SESSION_SNIPPET_MAX_CHARS: usize = 240;
/// Chars (trimmed) a `SearchSessions` query needs: shorter ones match half
/// the corpus. The daemon answers a shorter one with no hits.
pub const SESSION_SEARCH_MIN_CHARS: usize = 3;
/// Brackets around each match in a `SessionSearchHit::snippet` — control
/// characters, so no text a message carries is mistaken for one.
pub const SNIPPET_MATCH_START: char = '\u{1}';
pub const SNIPPET_MATCH_END: char = '\u{2}';
pub const MAX_TASK_TAIL_LINES: u32 = 2_000;
/// Bytes of one `ReadToolOutput` page: what `max_bytes: 0` asks for, and the cap on what a
/// client may ask.
pub const TOOL_OUTPUT_PAGE_BYTES: u32 = 64 * 1024;
pub const MAX_TOOL_OUTPUT_PAGE_BYTES: u32 = 256 * 1024;
/// `ReadToolOutput::offset` asking for the last page: the daemon starts it at the first line
/// beginning inside the final `max_bytes`.
pub const TOOL_OUTPUT_TAIL: u64 = u64::MAX;
/// Agent cards per snapshot (including main) or `Reply::Agents` page.
/// The byte budget may end a page earlier.
pub const SNAPSHOT_MAX_AGENTS: usize = 64;
pub const SNAPSHOT_MAX_TASKS: usize = 256;
pub const SNAPSHOT_MAX_TRANSCRIPT: usize = 1_000;
pub const SNAPSHOT_MAX_PENDING_PERMISSIONS: usize = 64;
/// Canonical PCM16 mono sample rate expected by voice RPCs.
pub const VOICE_SAMPLE_RATE: u32 = 16_000;
/// Maximum buffered audio per voice request (10 MiB ≈ 5.5 min of 16 kHz mono PCM16).
pub const VOICE_MAX_AUDIO_BYTES: usize = 10 * 1024 * 1024;
/// Maximum decoded PCM bytes in one `VoiceChunk`.
pub const VOICE_CHUNK_MAX_RAW_BYTES: usize = 96 * 1024;
/// Maximum base64 length accepted in one `VoiceChunk`.
pub const VOICE_CHUNK_MAX_B64_BYTES: usize = 132 * 1024;
pub const VOICE_LANGUAGE_MAX_CHARS: usize = 32;
pub const VOICE_PROMPT_MAX_CHARS: usize = 1_000;

/// Bumped on any wire-visible change: v2 added `SetZdr`/`SetModelFlag`,
/// `SessionMeta.zdr` and `ModelInfo.supported_efforts`; v3 added the git
/// requests (`GitLog`, `GitShow`, `GitDiff`) and their replies; v4 adds
/// `RefreshModels` + the `ModelsUpdated` broadcast; v5 adds
/// `ExplainPermission` + the `PermissionExplained` broadcast; v6 adds
/// the daemon-wide `SessionStatus` event for footer slot badges; v7 makes
/// `Attach::New` idempotent for one client/envelope id and orders attach
/// replies before session events; v8 adds the session `Resync` control marker
/// and separates attach request ids from stable idempotency keys; v9 adds
/// `SetNoticeLock` and the `NoticeLockChanged` broadcast; v12 adds
/// `ClearContext` and the `ContextCleared` broadcast; v13 adds the
/// `waiting_parent` agent status and the `agent_message` transcript item;
/// v14 adds `Subscribe` (shipped under 13 by mistake), `DebugStats`,
/// `ShutdownIfIdle`, the `ProviderWait` event, the `NoModel` attach reply, the
/// `allow_project` permission decision (with `PermissionRequest::project_rule`),
/// and session management: `DeleteSession`, `RenameSession`, `SearchSessions`
/// and the paged, cwd-scoped `ListSessions`; v15 adds `SteerAgent`
/// (UI child steer through `agent send`), `GetToolCall` + the
/// `ToolCallDetails` reply (durable tool inspection); v16 fixes the v15 wire:
/// the ten requests that carried a bare newtype/`bool`/enum as tuple content
/// (`SetEffort`, `SetMode`, `SetZdr`, `SetNoticeLock`, `StopAgent`, `KillTask`,
/// `AckTask`, `RemoveCronJob`, `RunCronJobNow`, `StopMonitor`) could never be
/// serialized — serde rejects a content tag on a scalar — so each now names
/// its field (`effort`, `mode`, `enabled`, `agent`, `task`, `id`). The variant
/// set is unchanged; the payload shapes are not, so an older client's
/// `stop_agent`/`set_mode` frame is refused at `Hello` instead of failing to
/// serialize on the way out; v17 adds `SetApiKey` (storing and validating an
/// API key in the credential store) and `CancelLogin` (aborting an in-flight
/// OAuth login and releasing its callback listener); v18 adds loop-transport
/// events `TransportRateLimit` (with `RateWindowInfo`) and global
/// `TransportEvicted`; v19 adds `SetApiKey.new_account` (store the key beside the
/// provider's existing accounts instead of replacing its API-key account — an
/// older daemon would silently ignore the field and overwrite), plus
/// `RefreshRateLimits` (an on-demand subscription-limit fetch), the
/// `RequestThroughput` event (one model request's output tokens and streaming
/// time) and `ModelInfo.measured_tps`, and the network autotune's
/// `NetworkStatus`/`NetworkRetest` requests with `Reply`/`Event::NetworkStatus`;
/// `ArchiveSession`, `ContextBreakdown` and `PruneContext` (with their replies) were
/// added to v19 without moving the number, on the owner's call; v20 adds `PinSession`
/// (`Reply::SessionPinned`, `SessionMeta.pinned`, every pinned session riding the first
/// `ListSessions` page) and `BulkSessions` (`Reply::SessionsBulk`, `BulkSessionOp`); v21
/// adds remote control: `RemoteStatus`, `RemoteStartPairing`, `RemoteCancelPairing`,
/// `RemoteRenameDevice` and `RemoteRevokeDevice` with `Reply::RemoteStatus`/`RemotePairing`
/// and the global `Event::RemoteStatus` (`RemoteLinkState`); v22 adds update detection:
/// `UpdateStatus`, `UpdateCheck`, `UpdateInstall` with `Reply`/`Event::UpdateStatus`
/// (`UpdatePhase`), and opt-in telemetry: `TelemetryStatus`, `TelemetrySetEnabled`,
/// `TelemetryNewId`, `TelemetryDeleteData` with `Reply::TelemetryStatus`; v23 adds the disk
/// footprint: `DiskUsage`, `DiskClearCache`, `DiskDeleteOldLogs` with `Reply::DiskUsage`; v24 adds
/// `ReadToolOutput` (a tool call's whole output in bounded pages) with `Reply::ToolOutputPage`, and
/// `ProgressSource::Measured` (a task's rate, measured from its process tree); v25 adds the files a
/// conversation names: `StatPaths` with `Reply::PathStats` and `ReadPath` with `Reply::PathPage`
/// (`PathKind`); v26 adds the saved usage resets of a ChatGPT plan: `ResetCredits` and
/// `RedeemResetCredit` with `Reply::ResetCredits`/`ResetRedeemed`, and renames the wire
/// identifiers with the product (the Noise prologue `pled-remote/1`, pairing codes
/// `pled://pair/…`, file links `pled://file/…`); v27 adds `McpCli` with `Reply::McpCli`
/// (`McpCliOp`): `pled mcp list|describe|call` of a session's command, answered from the
/// daemon's MCP pool; and `SetFusion` with `SessionMeta.fusion` (Devin Fusion: a lead model
/// plus one persistent sidekick; the session's model is the lead's route); v28 adds
/// `ReadPath.image` and `PathPage.image_base64` for bounded image previews; v29 adds the
/// optional frontend kind to `ClientHello` for opt-in usage reports; v30 adds
/// `FusionRejected` so each client can translate a refusal independently; v31 adds
/// `UpdateStatus.source` for the daemon's installer or package manager; v32 pages
/// agent cards via `SessionSnapshot.next_agent`, `GetAgents` and `Reply::Agents`;
/// v33 removes the terminal frontend kind, `Analyze`, git-history RPCs and notice-lock RPCs;
/// v34 adds file attachments: `UserMessage.files` (`FileAttachment`), `UploadChunk` with
/// `Reply::Upload` (a remote client's file, sent in pieces; the host names each upload with an
/// id the client repeats, `UploadChunk.upload` / `UploadProgress.upload`) and
/// `TranscriptKind::Files`; v35 adds voice input / speech-to-text RPCs (`VoiceStart`,
/// `VoiceChunk`, `VoiceFinish`, `VoiceCancel`, `Reply::VoiceStarted`/`VoiceFinished`,
/// `Event::VoiceTranscript`/`VoiceError`, `VoiceStreamMode`); v36 adds session cloning
/// (`CloneSession`, `Reply::SessionCloned`, `SessionMeta.parent_session`/`branched_from_seq`),
/// local-only remote pairing (`RemoteStartLocalPairing`), and `RemoteStatus.local_listen`;
/// v37 adds anonymous bug-report and feedback RPCs (`PreviewBugReport`, `SubmitBugReport`,
/// `SubmitFeedback`, `Reply::BugReportPreview`/`ReportSubmitted`, `BugCategory`,
/// `FeedbackCategory`, `ReportSource`); v39 adds `ImageSource::Upload` for chunked image uploads;
/// v40 adds cache-safe auto effort (`SetAutoEffort`, `AutoEffortMode`, `SessionMeta.auto_effort`,
/// `ModelInfo.supports_effort_updates`).
///
/// A client and a daemon of different builds that agree on this number trust
/// each other's wire, so a forgotten bump turns into a request the daemon cannot
/// parse and a client that waits for a reply that never comes. The guard test
/// next to [`PROTOCOL_SURFACE`] fails when the variant set changes without one.
pub const PROTOCOL_VERSION: u32 = 40;

/// `(PROTOCOL_VERSION, hash of the variant names of Request/Reply/Event and of
/// every enum they carry)` as of the last bump. Changing a variant set fails
/// `protocol_surface_tests`, whose message gives the new value; bump
/// [`PROTOCOL_VERSION`] together with it. A new wire enum belongs in that test's list.
pub const PROTOCOL_SURFACE: (u32, u64) = (40, 0x84b5282e39109143);

/// Message of the `Reply::Error` a daemon sends to a `Hello` with another protocol.
/// Clients of later builds read `daemon requires N` out of it to talk to an older
/// daemon (stop it, ask whether it is idle), so the wording is part of the wire.
pub fn protocol_mismatch_message(client: u32) -> String {
    format!(
        "protocol version mismatch: client protocol is {client}, daemon requires {PROTOCOL_VERSION}"
    )
}

/// The daemon protocol named by [`protocol_mismatch_message`] (any build's).
pub fn parse_protocol_mismatch(message: &str) -> Option<u32> {
    let (_, tail) = message.split_once("daemon requires ")?;
    let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Coarse frontend kind, never a window, user or device identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientFrontend {
    Gui,
    Acp,
    Run,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClientHello {
    pub client_id: ClientId,
    pub app_version: String,
    pub protocol: u32,
    /// Absent for daemon management and older clients negotiating a version mismatch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontend: Option<ClientFrontend>,
}

/// How a connection binds to a session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Attach {
    New {
        cwd: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<ModelRoute>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<Effort>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<Mode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<crate::economy::PromptVariant>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_turns: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_budget_usd: Option<f64>,
    },
    Resume {
        session: SessionId,
    },
    /// Most recently updated session for this cwd, else a new one.
    Latest {
        cwd: PathBuf,
    },
}

impl Request {
    /// Stable wire name (the serde `type` tag) for logs and error text —
    /// exhaustive so a new variant cannot ship without one.
    pub fn name(&self) -> &'static str {
        match self {
            Request::Hello(_) => "hello",
            Request::Attach(_) => "attach",
            Request::Detach => "detach",
            Request::CloseSession => "close_session",
            Request::UserMessage { .. } => "user_message",
            Request::UploadChunk { .. } => "upload_chunk",
            Request::Interrupt => "interrupt",
            Request::InterruptAll => "interrupt_all",
            Request::PermissionReply { .. } => "permission_reply",
            Request::ExplainPermission { .. } => "explain_permission",
            Request::SetModel(_) => "set_model",
            Request::SetFusion { .. } => "set_fusion",
            Request::SetEffort { .. } => "set_effort",
            Request::SetAutoEffort { .. } => "set_auto_effort",
            Request::SetMode { .. } => "set_mode",
            Request::SetZdr { .. } => "set_zdr",
            Request::SetModelFlag { .. } => "set_model_flag",
            Request::StopAgent { .. } => "stop_agent",
            Request::SteerAgent { .. } => "steer_agent",
            Request::GetToolCall { .. } => "get_tool_call",
            Request::ReadToolOutput { .. } => "read_tool_output",
            Request::StatPaths { .. } => "stat_paths",
            Request::ReadPath { .. } => "read_path",
            Request::KillTask { .. } => "kill_task",
            Request::AckTask { .. } => "ack_task",
            Request::GetSnapshot => "get_snapshot",
            Request::GetAgents { .. } => "get_agents",
            Request::GetHistory { .. } => "get_history",
            Request::RuntimeStats => "runtime_stats",
            Request::GetTaskOutput { .. } => "get_task_output",
            Request::ListSessions { .. } => "list_sessions",
            Request::DeleteSession { .. } => "delete_session",
            Request::RenameSession { .. } => "rename_session",
            Request::CloneSession { .. } => "clone_session",
            Request::ArchiveSession { .. } => "archive_session",
            Request::PinSession { .. } => "pin_session",
            Request::BulkSessions { .. } => "bulk_sessions",
            Request::ContextBreakdown => "context_breakdown",
            Request::PruneContext { .. } => "prune_context",
            Request::SearchSessions { .. } => "search_sessions",
            Request::ListModels => "list_models",
            Request::RefreshModels => "refresh_models",
            Request::Compact => "compact",
            Request::ClearContext => "clear_context",
            Request::DetachTurn => "detach_turn",
            Request::Shutdown { .. } => "shutdown",
            Request::ShutdownIfIdle => "shutdown_if_idle",
            Request::Ping => "ping",
            Request::ListMcpServers => "list_mcp_servers",
            Request::RestartMcpServer { .. } => "restart_mcp_server",
            Request::SetMcpServerEnabled { .. } => "set_mcp_server_enabled",
            Request::McpCli { .. } => "mcp_cli",
            Request::GetMcpPrompt { .. } => "get_mcp_prompt",
            Request::ListPlugins => "list_plugins",
            Request::ListSkills => "list_skills",
            Request::RunPluginCommand { .. } => "run_plugin_command",
            Request::BrowseMarketplace { .. } => "browse_marketplace",
            Request::InstallPlugin { .. } => "install_plugin",
            Request::UninstallPlugin { .. } => "uninstall_plugin",
            Request::AnswerQuestion { .. } => "answer_question",
            Request::ListCronJobs => "list_cron_jobs",
            Request::AddCronJob { .. } => "add_cron_job",
            Request::RemoveCronJob { .. } => "remove_cron_job",
            Request::SetCronEnabled { .. } => "set_cron_enabled",
            Request::RunCronJobNow { .. } => "run_cron_job_now",
            Request::ListMonitors => "list_monitors",
            Request::StopMonitor { .. } => "stop_monitor",
            Request::ListAuth => "list_auth",
            Request::Login { .. } => "login",
            Request::CancelLogin { .. } => "cancel_login",
            Request::RefreshRateLimits { .. } => "refresh_rate_limits",
            Request::ResetCredits { .. } => "reset_credits",
            Request::RedeemResetCredit { .. } => "redeem_reset_credit",
            Request::SetApiKey { .. } => "set_api_key",
            Request::Logout { .. } => "logout",
            Request::SetAuthAccount { .. } => "set_auth_account",
            Request::Subscribe { .. } => "subscribe",
            Request::DebugStats => "debug_stats",
            Request::NetworkStatus => "network_status",
            Request::NetworkRetest => "network_retest",
            Request::RemoteStatus => "remote_status",
            Request::RemoteStartPairing => "remote_start_pairing",
            Request::RemoteStartLocalPairing => "remote_start_local_pairing",
            Request::RemoteCancelPairing => "remote_cancel_pairing",
            Request::RemoteRenameDevice { .. } => "remote_rename_device",
            Request::RemoteRevokeDevice { .. } => "remote_revoke_device",
            Request::UpdateStatus => "update_status",
            Request::UpdateCheck => "update_check",
            Request::UpdateInstall => "update_install",
            Request::TelemetryStatus => "telemetry_status",
            Request::TelemetrySetEnabled { .. } => "telemetry_set_enabled",
            Request::TelemetryNewId => "telemetry_new_id",
            Request::TelemetryDeleteData => "telemetry_delete_data",
            Request::PreviewBugReport { .. } => "preview_bug_report",
            Request::SubmitBugReport { .. } => "submit_bug_report",
            Request::SubmitFeedback { .. } => "submit_feedback",
            Request::DiskUsage => "disk_usage",
            Request::DiskClearCache => "disk_clear_cache",
            Request::DiskDeleteOldLogs => "disk_delete_old_logs",
            Request::VoiceStart { .. } => "voice_start",
            Request::VoiceChunk { .. } => "voice_chunk",
            Request::VoiceFinish { .. } => "voice_finish",
            Request::VoiceCancel { .. } => "voice_cancel",
            Request::GetUsageOverview { .. } => "get_usage_overview",
            Request::GenerateMedia { .. } => "generate_media",
            Request::ListMemories { .. } => "list_memories",
            Request::SaveMemory { .. } => "save_memory",
            Request::DeleteMemory { .. } => "delete_memory",
            Request::SetMemoryPinned { .. } => "set_memory_pinned",
            Request::ListPermissionRules { .. } => "list_permission_rules",
            Request::MutatePermissionRule { .. } => "mutate_permission_rule",
            Request::ClearSessionPermissionGrants => "clear_session_permission_grants",
            Request::SetProfile { .. } => "set_profile",
            Request::McpAuth { .. } => "mcp_auth",
            Request::CancelMcpAuth { .. } => "cancel_mcp_auth",
            Request::McpLogout { .. } => "mcp_logout",
            Request::ReloadPlugins => "reload_plugins",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub id: u64,
    #[serde(flatten)]
    pub req: Request,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttachEnvelope {
    #[serde(flatten)]
    pub envelope: Envelope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    /// Optional cap on the initial main-agent transcript items returned in `Reply::Attached`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_limit: Option<u32>,
    /// Optional inclusive item-seq anchor from a client cache for contiguous delta attach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_item_seq: Option<u64>,
}

impl AttachEnvelope {
    pub fn new(id: u64, attach: Attach, idempotency_key: impl Into<String>) -> Self {
        Self {
            envelope: Envelope {
                id,
                req: Request::Attach(attach),
            },
            idempotency_key: Some(idempotency_key.into()),
            history_limit: None,
            after_item_seq: None,
        }
    }

    pub fn with_history_window(
        mut self,
        history_limit: Option<u32>,
        after_item_seq: Option<u64>,
    ) -> Self {
        self.history_limit = history_limit;
        self.after_item_seq = after_item_seq;
        self
    }

    /// Whether the wrapped request and the idempotency key fit the caps the wire
    /// contract sets. The key is a client-chosen string a daemon keeps per
    /// connection, so it is capped like every other free-form field.
    pub fn validate(&self) -> Result<(), LimitError> {
        self.envelope.req.validate()?;
        check_chars(
            "attach idempotency key",
            self.idempotency_key.as_deref().unwrap_or(""),
            IDEMPOTENCY_KEY_MAX_CHARS,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "channel", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum ServerMessage {
    Reply {
        id: u64,
        reply: Reply,
    },
    Event {
        seq: u64,
        event: Event,
    },
    Resync {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_seq: Option<u64>,
    },
}

#[cfg(test)]
#[path = "protocol_surface_tests.rs"]
mod protocol_surface_tests;

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod protocol_tests;
