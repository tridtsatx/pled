//! Client requests and their serde field names.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{AgentCursor, Attach, BulkSessionOp, ClientHello, SessionCursor};
use crate::fusion::FusionChoice;
use crate::ids::{
    AgentId, CallId, CronJobId, MonitorId, PermissionId, QuestionId, SessionId, TaskId,
};
use crate::message::ImageSource;
use crate::model::{AutoEffortMode, Effort, ModelFlags, ModelRoute};
use crate::question::QuestionAnswer;
use crate::schedule::CronSchedule;
use crate::state::{Mode, PermissionDecision};

/// Requested or resolved transport mode for a voice transcription stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceStreamMode {
    #[default]
    Auto,
    Streaming,
    Batch,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Hello(ClientHello),
    Attach(Attach),
    Detach,
    /// Close the attached Core session and release its runtime resources.
    CloseSession,
    /// Starts a turn when idle; queued as a steer injection while a turn runs.
    UserMessage {
        text: String,
        /// Images attached to the prompt (`[Image N]` paste chips, `@`-refs);
        /// appended to the user message as `ContentBlock::Image` blocks.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<ImageSource>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<String>,
        /// Images sent with the message (at most [`crate::MAX_IMAGES_PER_MESSAGE`]).
        /// Old clients omit the field.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<crate::Attachment>,
        /// Files and folders the message attaches (at most [`crate::MAX_FILES_PER_MESSAGE`]).
        /// The model gets a reference to each, not the content; the session's read-only
        /// tools may read them without asking. Old clients omit the field.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<crate::FileAttachment>,
    },
    /// One piece of a file a remote client sends to the host so a message can attach it
    /// (`Reply::Upload`; needs no session). The client sends the pieces in order, each after
    /// the reply to the one before, the first with `offset` 0 and no `upload`; the host
    /// names the upload in its reply and the client repeats that id with every later piece.
    /// The host verifies `sha256` when the last piece lands and then keeps the file under it
    /// for `FileAttachment::Upload`. A file the host already holds answers `done` at once.
    UploadChunk {
        /// Lowercase hex SHA-256 of the whole file.
        sha256: String,
        /// The file's name: the host shows it as given (cleaned of control and invisible
        /// format characters) and stores the file under a safe name derived from it.
        name: String,
        /// Bytes in the whole file (at most [`crate::MAX_UPLOAD_BYTES`]).
        size: u64,
        /// Where `data` starts. 0 with no `upload` starts a new upload; with an `upload`,
        /// `offset` must be what the host holds of it so far.
        offset: u64,
        /// The id the host gave this upload in its first reply (`UploadProgress::upload`);
        /// `None` on the first piece. A host that no longer knows the id (the upload was
        /// dropped, or the connection ended) refuses the piece: start over without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upload: Option<String>,
        /// Standard base64 of at most [`crate::UPLOAD_CHUNK_BYTES`] bytes.
        data: String,
    },
    /// Cancel the running turn (history is kept).
    Interrupt,
    /// Cancel every running agent in the session (main + subagents).
    InterruptAll,
    PermissionReply {
        permission: PermissionId,
        decision: PermissionDecision,
        /// Optional note attached to a `Deny` (e.g. why the call was refused);
        /// reaches the model and the transcript verbatim.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Ask the daemon to explain a pending permission: a detached one-shot
    /// model call describes the gated tool call and rates its danger. The
    /// reply is `Reply::Ok` once the task is accepted (or `Reply::Error` when
    /// the id is unknown/already resolved); the result arrives later as
    /// `Event::PermissionExplained` and never changes the decision itself.
    ExplainPermission {
        permission: PermissionId,
    },
    SetModel(ModelRoute),
    /// Turn Devin Fusion on (`Some`, each unset half chosen by the daemon) or off
    /// (`None`; the session stays on the lead's model). The session's model
    /// becomes the lead's route.
    SetFusion {
        fusion: Option<FusionChoice>,
    },
    SetEffort {
        effort: Effort,
    },
    /// Enable or disable cache-safe automatic reasoning effort for the session.
    SetAutoEffort {
        mode: AutoEffortMode,
    },
    SetMode {
        mode: Mode,
    },
    /// Toggle zero-data-retention for the session (`zdr = "session"` config).
    SetZdr {
        enabled: bool,
    },
    /// Update user flags for one model route (`provider/model` key) in this session.
    SetModelFlag {
        model: String,
        flags: ModelFlags,
    },
    StopAgent {
        agent: AgentId,
    },
    /// Steer one live subagent directly (UI child steer): delivered through the
    /// existing `agent send` path so both transcripts record it. `main` is
    /// rejected here — steer the main agent with `UserMessage`.
    SteerAgent {
        agent: AgentId,
        text: String,
        #[serde(default)]
        resume_stopped: bool,
    },
    /// Full args/result/patch for one tool call (UI expand). Detail lives in
    /// `pled-harness-core::tool_inspection`; this crate only carries the DTO.
    GetToolCall {
        agent: AgentId,
        call_id: CallId,
    },
    /// One page of a tool call's whole output (`Reply::ToolOutputPage`), from `offset` bytes
    /// on: the command's spooled output while the daemon still holds it, else the stored
    /// result. `max_bytes` 0 asks for [`super::TOOL_OUTPUT_PAGE_BYTES`]; larger than
    /// [`super::MAX_TOOL_OUTPUT_PAGE_BYTES`] is refused. The next page starts at the reply's `next`;
    /// [`super::TOOL_OUTPUT_TAIL`] as `offset` asks for the last page.
    ReadToolOutput {
        agent: AgentId,
        call_id: CallId,
        #[serde(default)]
        offset: u64,
        #[serde(default)]
        max_bytes: u32,
    },
    /// Which of `paths` (absolute, `~/…`, or relative to the session's cwd; `pled://file/` and
    /// `file://` prefixes allowed) exist and what they are (`Reply::PathStats`): at most
    /// [`crate::path_read::MAX_STAT_PATHS`]. Missing paths and paths the daemon does not serve are left out.
    StatPaths {
        paths: Vec<String>,
    },
    /// One page of the file at `path` (resolved as in `StatPaths`) from `offset` bytes on, or
    /// the first entries of the folder there (`Reply::PathPage`). Paging as `ReadToolOutput`:
    /// `max_bytes` 0 asks for [`super::TOOL_OUTPUT_PAGE_BYTES`], [`super::TOOL_OUTPUT_TAIL`] the last page.
    ReadPath {
        path: String,
        #[serde(default)]
        offset: u64,
        #[serde(default)]
        max_bytes: u32,
        /// Request a bounded image preview instead of a text page (no paging).
        #[serde(default)]
        image: bool,
    },
    KillTask {
        task: TaskId,
    },
    /// Mark a failed task as seen (clears the red counter).
    AckTask {
        task: TaskId,
    },
    GetSnapshot,
    /// Continue the attached session's subagent list strictly after the cursor
    /// from `SessionSnapshot.next_agent` or the previous `Reply::Agents.next`.
    GetAgents {
        after: AgentCursor,
    },
    GetHistory {
        agent: AgentId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before_seq: Option<u64>,
        limit: u32,
    },
    GetTaskOutput {
        task: TaskId,
        tail_lines: u32,
    },
    /// Read the runtime's own instrumentation: resident sessions and agents,
    /// transcript bytes, session-open and history-page timings, the single store
    /// writer, and the provider governors. Read-only and on demand — nothing
    /// polls these, so an idle daemon pays for them not at all.
    RuntimeStats,
    /// One page of stored sessions, most recently updated first
    /// (`Reply::Sessions`). `cwd` keeps the sessions created in that
    /// directory; `before` is the `next` of the page before this one.
    ListSessions {
        limit: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<SessionCursor>,
    },
    /// Delete a stored session for good: its history, agents, tasks and their
    /// output spools (`Reply::SessionDeleted`). Refused while a client is
    /// attached to it or it still runs work.
    DeleteSession {
        session: SessionId,
    },
    /// Hide a stored session from the list (`archived: true`) or bring it back
    /// (`Reply::SessionArchived`). Nothing is deleted: `ListSessions` skips an archived
    /// session, `SearchSessions` still finds it.
    ArchiveSession {
        session: SessionId,
        archived: bool,
    },
    /// Pin a stored session to the top of the list (`pinned: true`) or unpin it
    /// (`Reply::SessionPinned`). At most [`super::MAX_PINNED_SESSIONS`] are pinned at once; the
    /// first page of `ListSessions` carries all of them, however old.
    PinSession {
        session: SessionId,
        pinned: bool,
    },
    /// Archive or delete several sessions in one go (`Reply::SessionsBulk`): each one as
    /// `ArchiveSession { archived: true }` / `DeleteSession` would, and one that refuses
    /// (open, running work, gone) lands in `failed` while the rest still go through.
    BulkSessions {
        sessions: Vec<SessionId>,
        op: BulkSessionOp,
    },
    /// What this session's context window is made of, item by item
    /// (`Reply::ContextBreakdown`): read-only, a local estimate, no model call.
    ContextBreakdown,
    /// Replace the tool results the breakdown marks as droppable with short stubs, the
    /// way compaction's mechanical shake does — except the ids in `keep`
    /// (`Reply::ContextPruned`). The model's history changes, so the provider cache
    /// restarts from the first replaced result.
    PruneContext {
        #[serde(default)]
        keep: Vec<String>,
    },
    /// Name a session; `None` (or a blank name) goes back to the title taken
    /// from the first prompt (`Reply::SessionRenamed`; clients attached to it
    /// also get `Event::SessionUpdated`).
    RenameSession {
        session: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Fork a stored session into a new session (`Reply::SessionCloned`).
    /// Copies history up to `upto_item_seq` (inclusive) when given, or the whole
    /// main-agent history otherwise; `exclusive: true` stops strictly before
    /// `upto_item_seq`.
    CloneSession {
        session: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upto_item_seq: Option<u64>,
        #[serde(default)]
        exclusive: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Full-text search over stored messages: one hit per session, best match
    /// first, with an excerpt (`Reply::SessionSearch`). `cwd` narrows it like
    /// `ListSessions`; `limit` 0 means [`super::MAX_SESSION_SEARCH_HITS`].
    SearchSessions {
        query: String,
        limit: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    ListModels,
    /// Force a re-fetch of every provider's model catalog, bypassing the cache
    /// TTL (`Reply::Models`; an `Event::ModelsUpdated` broadcast follows).
    RefreshModels,
    Compact,
    /// Reset the conversation in place: same session id, model context wiped.
    /// Running agents are interrupted first; subagents are dropped. Every
    /// attached client resets on the `Event::ContextCleared` that follows.
    ClearContext,
    /// Detach a running turn on the main agent into a background subagent.
    DetachTurn,
    /// Ask the daemon to exit. With `force` it exits now (`Reply::Ok`). Without
    /// it, a daemon with no running work exits now (`Reply::Ok`); otherwise it
    /// answers `Reply::Busy` and exits once that work is done, still serving
    /// clients meanwhile. Running work: turns, subagents, tasks, live monitors —
    /// not cron jobs, which are stored and resume with their session.
    Shutdown {
        force: bool,
    },
    /// Exit now when there is no running work (`Reply::Ok`, as `Shutdown`
    /// defines it), else answer `Reply::Busy` and keep running as if never asked.
    /// The check and the exit run back to back on the daemon's connection task,
    /// so only a turn another client starts in that instant can be cut off —
    /// unlike a client-side check followed by a separate `Shutdown`.
    ShutdownIfIdle,
    Ping,
    /// MCP servers with their status (`Reply::McpServers`).
    ListMcpServers,
    /// Restart one MCP server.
    RestartMcpServer {
        server: String,
    },
    /// Enable/disable one MCP server for the daemon lifetime.
    SetMcpServerEnabled {
        server: String,
        enabled: bool,
    },
    /// `pled mcp list|describe|call` run by a tool subprocess of `session`
    /// (`Reply::McpCli`). Needs no attach: the command is a fresh connection.
    McpCli {
        session: SessionId,
        op: Box<crate::mcp_cli::McpCliOp>,
    },
    /// Render an MCP prompt (`Reply::McpPrompt`).
    GetMcpPrompt {
        server: String,
        name: String,
        #[serde(default)]
        args: BTreeMap<String, String>,
    },
    /// Loaded plugins (`Reply::Plugins`).
    ListPlugins,
    /// The attached session's skills, project ones over global ones
    /// (`Reply::Skills`).
    ListSkills,
    /// Run a plugin slash command (`Reply::PluginCommand`).
    RunPluginCommand {
        name: String,
        args: String,
    },
    /// Plugins a marketplace offers (`Reply::MarketplacePlugins`).
    BrowseMarketplace {
        /// `owner/repo`, `owner/repo@ref`, or an https URL to a marketplace.json.
        source: String,
        /// Free-text filter over name, description, category and keywords.
        #[serde(default)]
        query: String,
    },
    /// Install one plugin from a marketplace (`Reply::MarketplacePlugins`).
    InstallPlugin {
        source: String,
        name: String,
    },
    /// Remove a plugin Pled Harness installed (`Reply::MarketplacePlugins`).
    UninstallPlugin {
        name: String,
    },
    /// Answer a question the model asked (`Event::QuestionAsked`).
    AnswerQuestion {
        question: QuestionId,
        answer: QuestionAnswer,
    },
    /// Cron jobs of the attached session (`Reply::CronJobs`).
    ListCronJobs,
    /// Register a scheduled prompt (`Reply::CronJobs` with the new job appended).
    AddCronJob {
        name: String,
        schedule: CronSchedule,
        prompt: String,
    },
    RemoveCronJob {
        id: CronJobId,
    },
    SetCronEnabled {
        id: CronJobId,
        enabled: bool,
    },
    /// Fire a job outside its schedule (`Reply::Ok`).
    RunCronJobNow {
        id: CronJobId,
    },
    /// Monitors of the attached session (`Reply::Monitors`).
    ListMonitors,
    StopMonitor {
        id: MonitorId,
    },
    /// Providers with their credential status (`Reply::AuthStatus`).
    ListAuth,
    /// Start a login flow for one provider. Progress arrives as `Event::LoginProgress`,
    /// the immediate reply is `Reply::Ok`.
    Login {
        provider: String,
    },
    /// Abort an in-flight OAuth login for `provider`, releasing its callback listener
    /// (`Reply::Ok`).
    CancelLogin {
        provider: String,
    },
    /// Fetch `provider`'s subscription usage windows when it has an endpoint for
    /// them (`Reply::Ok` at once; the windows arrive as `Event::TransportRateLimit`,
    /// nothing arrives when the provider has none). The daemon throttles repeats.
    RefreshRateLimits {
        provider: String,
    },
    /// The saved usage resets of `provider`'s ChatGPT login and when each expires
    /// (`Reply::ResetCredits`; `supported: false` for any other provider). Needs no session.
    ResetCredits {
        provider: String,
    },
    /// Spend one saved reset of `provider`'s ChatGPT login, the soonest-expiring
    /// (`Reply::ResetRedeemed`). Needs no session.
    RedeemResetCredit {
        provider: String,
    },
    /// Validate (when the provider can list models) and store an API key (or a
    /// shared Devin session token) in the credential store (`Reply::AuthStatus`);
    /// the credential becomes the active account. By default it replaces the
    /// provider's API-key account; with `new_account` it is added beside the
    /// existing accounts (an account already holding this exact credential is
    /// reused, not duplicated). Optional `extra` carries non-secret endpoint
    /// metadata (e.g. `api_server_url` for `devin`).
    SetApiKey {
        provider: String,
        key: String,
        #[serde(default)]
        new_account: bool,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        extra: BTreeMap<String, String>,
    },
    /// Drop stored credentials (`Reply::AuthStatus`). Without `label`, every account
    /// of the provider is removed.
    Logout {
        provider: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Pick which stored account a provider uses (`Reply::AuthStatus`).
    SetAuthAccount {
        provider: String,
        label: String,
    },
    /// Narrow which agents' high-volume events (`TextDelta`, `ReasoningDelta`,
    /// `ItemAdded`, `ItemUpdated`, `AgentUpdated`) this connection receives; replaces the
    /// previous subscription (`Reply::Ok`). `AgentUpdated` of other agents is coalesced to
    /// at most 2 per second per agent. Session-level events always pass. A connection that
    /// never sends this gets everything (`all = true`). The daemon keeps at most 64 ids.
    Subscribe {
        #[serde(default)]
        agents: Vec<AgentId>,
        #[serde(default)]
        all: bool,
    },
    /// Daemon counters for benchmarks and diagnostics (`Reply::DebugStats`). Computed on
    /// request only.
    DebugStats,
    /// The network autotune's state (`Reply::NetworkStatus`).
    NetworkStatus,
    /// Measure the resolvers again now (`Reply::NetworkStatus` with `measuring`;
    /// the result arrives as `Event::NetworkStatus`).
    NetworkRetest,
    /// Remote control: the relay link, the paired devices and any open pairing offer
    /// (`Reply::RemoteStatus`). Needs no session.
    RemoteStatus,
    /// Open a pairing offer: a one-time secret good for [`crate::remote::REMOTE_PAIRING_TTL_SECS`]
    /// (`Reply::RemotePairing`; the offer replaces an earlier open one). Refused
    /// while `remote.enabled` is off and for a remote connection — a paired device
    /// cannot pair another.
    RemoteStartPairing,
    /// Open a local-only pairing offer for the loopback listener (`Reply::RemotePairing`).
    /// Local connections only.
    RemoteStartLocalPairing,
    /// Close the open pairing offer (`Reply::RemoteStatus`).
    RemoteCancelPairing,
    /// Rename a paired device (`Reply::RemoteStatus`). Local connections only.
    RemoteRenameDevice {
        device: String,
        name: String,
    },
    /// Forget a paired device and end its session now (`Reply::RemoteStatus`).
    /// Local connections only.
    RemoteRevokeDevice {
        device: String,
    },
    /// What the daemon knows about newer releases (`Reply::UpdateStatus`). Needs no session.
    UpdateStatus,
    /// Ask the release server now, ignoring the 24 h gate (`Reply::UpdateStatus` with
    /// phase `checking`; the answer arrives as `Event::UpdateStatus`).
    UpdateCheck,
    /// Download, verify and install the newest release over the running binary
    /// (`Reply::UpdateStatus` with phase `installing`; the end arrives as
    /// `Event::UpdateStatus`). Refused for builds that are not a published variant.
    UpdateInstall,
    /// Opt-in anonymous telemetry: on or off, the id and the page URL, the last report
    /// (`Reply::TelemetryStatus`). Only local clients get the id and URL. Needs no session.
    TelemetryStatus,
    /// Turn telemetry on or off and write it to `[telemetry]` (`Reply::TelemetryStatus`).
    /// Turning it on makes the id; turning it off drops what was counted.
    TelemetrySetEnabled {
        enabled: bool,
    },
    /// Replace the id with a new random one (`Reply::TelemetryStatus`); what the old id
    /// sent stays on the server until it is deleted.
    TelemetryNewId,
    /// Delete everything the server holds under the current id (`Reply::TelemetryStatus`
    /// once it is gone, `Reply::Error` when the server cannot be reached).
    TelemetryDeleteData,
    /// Build and privacy-audit an anonymous bug report without sending (`Reply::BugReportPreview`).
    /// Local connections only; needs no session.
    PreviewBugReport {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<SessionId>,
        source: crate::reports::ReportSource,
        category: crate::reports::BugCategory,
        title: String,
        description: String,
        include_diagnostics: bool,
    },
    /// Build, privacy-audit, and send an anonymous bug report (`Reply::ReportSubmitted`).
    /// Local connections only; needs no session.
    SubmitBugReport {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<SessionId>,
        source: crate::reports::ReportSource,
        category: crate::reports::BugCategory,
        title: String,
        description: String,
        include_diagnostics: bool,
    },
    /// Build, privacy-audit, and send anonymous product feedback (`Reply::ReportSubmitted`).
    /// Local connections only; needs no session.
    SubmitFeedback {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<SessionId>,
        source: crate::reports::ReportSource,
        category: crate::reports::FeedbackCategory,
        message: String,
    },
    /// What Pled Harness occupies on disk, by part (`Reply::DiskUsage`). Needs no session.
    DiskUsage,
    /// Empty the cache directory while no turn runs (`Reply::DiskUsage` after the clear, its
    /// `message` saying what happened). Local connections only.
    DiskClearCache,
    /// Delete the rotated logs (`*.log.1`), never the live ones (`Reply::DiskUsage`).
    /// Local connections only.
    DiskDeleteOldLogs,
    /// Start a connection-scoped voice transcription stream (`Reply::VoiceStarted`).
    /// Needs no session.
    VoiceStart {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
        #[serde(default)]
        mode: VoiceStreamMode,
    },
    /// Append one PCM16 mono 16 kHz chunk (standard base64) to the active voice stream.
    /// Needs no session.
    VoiceChunk {
        stream_id: String,
        pcm_base64: String,
    },
    /// Finish capturing and finalize transcription (`Reply::VoiceFinished`).
    /// Needs no session.
    VoiceFinish {
        stream_id: String,
    },
    /// Cancel and discard the active voice stream (`Reply::Ok`).
    /// Needs no session.
    VoiceCancel {
        stream_id: String,
    },
    /// Live provider quotas, credit balances, and SQLite spend rollups (`Reply::UsageOverview`).
    /// Needs no session.
    GetUsageOverview {
        #[serde(default)]
        period: crate::usage_overview::UsagePeriod,
        #[serde(default)]
        refresh_quotas: bool,
    },
    /// Generate an image or video (`Reply::MediaGenerated`). Needs no session.
    GenerateMedia {
        kind: crate::media::MediaKind,
        prompt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aspect_ratio: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_secs: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u8>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reference_images: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_path: Option<String>,
    },
    /// List or search `memory.db` notes (read-only; never bumps recall counts). Needs no session.
    ListMemories {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<crate::admin::MemoryScopeWire>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<crate::admin::MemoryKindWire>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    /// Create or update a `memory.db` note (`Reply::MemorySaved`). Local connections only.
    SaveMemory {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        scope: crate::admin::MemoryScopeWire,
        kind: crate::admin::MemoryKindWire,
        title: String,
        text: String,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        pinned: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    /// Delete a `memory.db` note (`Reply::Ok`). Local connections only.
    DeleteMemory {
        id: String,
        scope: crate::admin::MemoryScopeWire,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    /// Pin or unpin a `memory.db` note (`Reply::MemorySaved`). Local connections only.
    SetMemoryPinned {
        id: String,
        scope: crate::admin::MemoryScopeWire,
        pinned: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    /// List global, project, and active-session permission rules (`Reply::PermissionRules`).
    /// Needs no session.
    ListPermissionRules {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    /// Add or remove a global/project/session permission rule (`Reply::PermissionRules`).
    /// Local connections only.
    MutatePermissionRule {
        scope: crate::admin::PermissionRuleScopeWire,
        kind: crate::admin::PermissionRuleKindWire,
        rule: String,
        #[serde(default)]
        remove: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    /// Clear all runtime `AllowSession` grants for the attached session (`Reply::Ok`).
    ClearSessionPermissionGrants,
    /// Override the attached session's prompt profile (`Reply::Ok`).
    SetProfile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<crate::economy::PromptVariant>,
    },
    /// Start interactive OAuth login for an HTTP MCP server (`Event::LoginProgress` with `mcp:<server>`).
    /// Local connections only; needs no session.
    McpAuth {
        server: String,
    },
    /// Cancel an in-progress MCP OAuth flow (`Reply::Ok`). Local connections only.
    CancelMcpAuth {
        server: String,
    },
    /// Clear stored OAuth tokens for an MCP server (`Reply::Ok`). Local connections only.
    McpLogout {
        server: String,
    },
    /// Hot-reload disk plugins into the running daemon (`Reply::Plugins`). Local connections only.
    ReloadPlugins,
}
