//! Frontend-agnostic client state: session transcript, rail, files, git, input,
//! prompt/attach/resync barriers, slots, toasts, and daemon event folding.

pub mod activity;
pub mod events;
pub mod files;
pub mod git;
pub mod history_store;
pub mod input;
pub mod pasted_text;
pub mod questions;
pub mod rail;
pub mod rate_limit_clock;
pub mod reset_credits;
pub mod session;
pub mod session_list;
pub mod slots;
pub mod stats;
pub mod task_output;
pub mod throughput;
pub mod transcript;
pub mod wait;

mod attach;
mod barriers;
mod client_events;
mod fusion;
mod fusion_selectors;
mod instructions;
mod new_session;
mod notices;
mod onboarding;
mod pickers;
mod remote;
mod ticks;
mod update;
pub use update::install_hint;

#[cfg(test)]
mod picker_tests;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;

use pled_harness_types::time::now_ms;
use pled_harness_types::{
    AgentId, Config, Effort, Event, MarketplacePluginInfo, McpServerInfo, Mode, ModelFlags,
    ModelInfo, ModelRoute, PluginInfo, SessionMeta, TranscriptKind,
};

pub use barriers::RequestBarrier;
pub use client_events::RESYNC_DEBOUNCE_MS;
pub use files::FilesState;
pub use fusion::{
    default_fusion_choice, fusion_chip_text, fusion_entry, fusion_selectable_models, is_sidekick,
    route_display_name, set_fusion_action,
};
pub use fusion_selectors::{FusionHalf, FusionSelectors};
pub use git::{GitDiffInfo, GitState};
pub use input::InputState;
pub use instructions::{INSTRUCTION_HINTS_CAP, found_notice, instructions_status, large_notice};
pub use new_session::inherited_attach;
pub use notices::{
    AlertKind, BACKGROUND_NOTICE_MIN_MS, TOAST_EXIT_MS, TOAST_MAX, TOAST_TTL_SECS, Toast,
    background_worth_reporting, turn_alert,
};
pub use onboarding::{ConfigCheck, config_check_notice, config_notice, is_no_model};
pub use pickers::{PrefsDelta, PrefsOutbox, RECENT_CAP, nearest_supported_effort, zdr_active};
pub use questions::{PendingQuestions, QuestionFocus};
pub use rail::RailState;
pub use remote::PairWait;
pub use session::{
    ChordCode, ChordKey, ChordModifiers, PanelDiff, PanelState, PanelTarget, PendingAttach,
    PromptBatch, SessionContext, SessionState, UiContext, UserMessageInFlight,
};
pub use slots::{NUM_SLOTS, SessionSlot};
pub use ticks::{OVERLAY_GROW_MS, PULSE_FRAMES, WELCOME_ANIM_MS};
pub use transcript::{
    BackgroundKind, BackgroundOutcome, BackgroundResult, Cell, CellKind, PermExplain, Transcript,
    TranscriptRender,
};

/// Maximum loop-transport providers tracked in [`ClientState::transport_rate_limits`].
/// Owner: [`ClientState`]; freed on drop.
pub const MAX_TRANSPORT_RATE_LIMIT_PROVIDERS: usize = 16;

/// AGENTS ⇄ SESSION switch debounce (spec §5).
pub const IDLE_DEBOUNCE_MS: u64 = 2000;

/// A selection copy prepared for the frontend event loop to write to the
/// clipboard off the frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCopy {
    pub text: String,
    /// Auto-copied selections report how to turn the feature off.
    pub auto: bool,
}

/// Connection state shown in the footer / as a notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Connection {
    /// First frame is already painted; socket connect / daemon spawn / attach
    /// are still in flight.
    Connecting,
    Connected,
    Reconnecting {
        attempt: u32,
    },
    Disconnected {
        reason: String,
    },
}

/// Frontend-specific hooks consulted while folding daemon and client events
/// into [`ClientState`]. Default implementations are no-ops (`impl EventHooks for ()`).
pub trait EventHooks {
    /// The panel target currently focused by the frontend, if any.
    fn focused_panel_target(&self) -> Option<PanelTarget> {
        None
    }

    /// Subagent currently highlighted by an agent selector or overlay, if any.
    fn highlighted_agent(&self, _rail: &RailState) -> Option<AgentId> {
        None
    }

    /// Whether a menu showing touched files (e.g. Files submenu or hub) is open.
    fn files_menu_open(&self) -> bool {
        false
    }

    /// Whether any overlay that might list subagents is open.
    fn overlay_open(&self) -> bool {
        false
    }

    /// A subagent transitioned to a non-live status (e.g. stop following it).
    fn on_agent_finished(&mut self, _agent: &AgentId) {}

    /// Pending model questions became non-empty (`true`) or empty (`false`).
    fn on_questions_active(&mut self, _active: bool) {}

    /// The conversation context was cleared (`/clear` / `ContextCleared`).
    fn on_context_cleared(&mut self) {}

    /// A user-attention event occurred (finished long turn, permission, question).
    fn on_alert(&mut self, _kind: AlertKind, _body: &str) {}

    /// Inline login progress update for an open provider/model palette.
    fn on_login_progress(&mut self, _provider: &str, _stage: &pled_harness_types::LoginStage) {}
}

impl EventHooks for () {}

/// UI-agnostic client state shared across frontends (ratatui TUI, GPUI GUI).
///
/// `T` is the frontend-owned transcript rendering/cache state (defaults to `()`),
/// and `D` is the frontend-owned rendered-diff cache (defaults to `()`).
pub struct ClientState<T: TranscriptRender = (), D = ()> {
    pub config: Config,
    /// Footer status text set by a plugin via `pled.status` (plugin name, text).
    pub plugin_status: Option<(String, String)>,
    pub paths: pled_harness_config::Paths,
    pub app_version: String,
    pub connection: Connection,
    pub event_connection_epoch: u64,
    pub event_session_epoch: u64,
    pub awaiting_snapshot: bool,
    snapshot_rebase_allowed: bool,
    reconnect_snapshot_pending: bool,
    global_refresh_in_flight: bool,
    global_refresh_remaining: usize,
    global_refresh_context: Option<UiContext>,
    pub session: SessionState<T, D>,
    pub toasts: VecDeque<Toast>,
    /// Models for the picker (filled by `ListModels`).
    pub models: Vec<ModelInfo>,
    /// MCP servers for the picker (filled by `ListMcpServers`, seeded from the
    /// disk cache at startup).
    pub mcp_servers: Vec<McpServerInfo>,
    /// The configured marketplace's listing (filled by `BrowseMarketplace`,
    /// seeded from the disk cache at startup).
    pub marketplace: Vec<MarketplacePluginInfo>,
    /// Per-list cache health — which sections came from disk, which refreshed,
    /// which are still in flight. Drives `loading…`/`offline copy` (§8.2).
    pub lists: crate::cache::Lists,
    /// The on-disk list cache. `run` points it at `paths.cache_dir` before the
    /// first frame; until then it is a benign no-op directory.
    pub cache: crate::cache::DiskCache,
    /// When this client run started — the TTL baseline for session-scoped
    /// cache entries (anything written before this is `offline copy` material).
    pub session_start_ms: u64,
    /// Per-route flags (`zdr_capable`, `favorite`) mirroring `prefs.toml`;
    /// written through `save_pref_model_flags` and pushed to the daemon via
    /// `Request::SetModelFlag`.
    pub model_flags: HashMap<String, ModelFlags>,
    /// Recently used routes, most recent first (`prefs.toml`
    /// `recent_models`); the model palette's `RECENT` group.
    pub recent_models: Vec<String>,
    /// Providers with auth status for the model palette (filled by `ListAuth`
    /// or `AuthUpdated`).
    pub auth_providers: Vec<pled_harness_types::ProviderAuthInfo>,
    /// Latest subscription rate-limit windows reported per loop-transport
    /// provider (`Event::TransportRateLimit`), capped at [`MAX_TRANSPORT_RATE_LIMIT_PROVIDERS`].
    pub transport_rate_limits: BTreeMap<String, Vec<pled_harness_types::RateWindowInfo>>,
    /// When `transport_rate_limits` entries arrived and were last asked for.
    pub rate_limit_clock: rate_limit_clock::RateLimitClock,
    /// The saved usage resets of the providers asked about (`Reply::ResetCredits`).
    pub reset: reset_credits::ResetCreditsState,
    /// The attached session's main-agent output speed (`Event::RequestThroughput`).
    pub throughput: throughput::ThroughputMeter,
    /// The daemon's network autotune (`Reply`/`Event::NetworkStatus`); `None`
    /// until the first `Request::NetworkStatus` answers.
    pub network_status: Option<Box<pled_harness_types::NetworkStatus>>,
    /// The daemon's remote-control state (`Reply`/`Event::RemoteStatus`); `None` until
    /// the first `Request::RemoteStatus` answers.
    pub remote_status: Option<Box<pled_harness_types::RemoteStatus>>,
    /// What the daemon knows about newer releases (`Reply`/`Event::UpdateStatus`); `None`
    /// until the first `Request::UpdateStatus` answers.
    pub update_status: Option<Box<pled_harness_types::UpdateStatus>>,
    /// Opt-in telemetry: on or off, the id and its page (`Reply::TelemetryStatus`); `None`
    /// until the first `Request::TelemetryStatus` answers.
    pub telemetry_status: Option<Box<pled_harness_types::TelemetryStatus>>,
    /// What Pled Harness occupies on disk (`Reply::DiskUsage`); `None` until the Disk settings
    /// page asks.
    pub disk_usage: Option<Box<pled_harness_types::DiskUsage>>,
    /// The open pairing offer (`Reply::RemotePairing`): shown by the Remote page as a QR
    /// code; dropped when the status says no offer is open any more.
    pub remote_pairing: Option<Box<pled_harness_types::RemotePairing>>,
    /// `/remote` was typed: the next pairing offer also goes into the transcript.
    pub remote_announce: bool,
    /// `/remote` waits for remote control and the relay link before it opens an offer.
    pub remote_pair: remote::PairWait,
    /// `/telemetry` was typed: the next telemetry status also goes into the transcript.
    pub telemetry_announce: bool,
    /// Say a new release in the transcript (a terminal frontend; the GUI has a chip).
    pub update_notices: bool,
    /// What the last such notice said, so the same release is announced once.
    pub update_noticed: Option<String>,
    /// The semantic memory layer (`Reply`/`Event::MemoryStatus`): embedder, local model, vector
    /// counts and the running job; `None` until the first `Request::Memory` answers.
    pub memory_status: Option<Box<pled_harness_types::MemoryStatus>>,
    /// The attached session's sandbox (`Reply`/`Event::SandboxStatus`): mode, a
    /// project file awaiting approval, warnings, a degraded OS layer. `None`
    /// until the first answer after an attach.
    pub sandbox_status: Option<Box<pled_harness_types::SandboxStatus>>,
    /// SHA-256 of the project file whose consent prompt the user denied: the
    /// prompt stays hidden until the file's content changes.
    pub sandbox_dismissed: Option<String>,
    pub sessions: Vec<SessionMeta>,
    /// Scope, paging, armed delete and FTS hits of `sessions`.
    pub session_list: session_list::SessionList,
    pub plugins: Vec<PluginInfo>,
    /// Set by any mutation; cleared after a frame is drawn.
    pub dirty: bool,
    /// Set by the animation tick; cleared after a frame is drawn. Paced by
    /// the animation clock (`ui.animation`), not the content clock (`ui.ups`).
    pub dirty_anim: bool,
    pub quit: bool,
    /// Mascot shown in the header banner; random per run, fixed for the session.
    pub mascot: transcript::MascotKind,
    /// Whether the frontend takes RGB; decided once at startup and reused by
    /// the theme and the mascot.
    pub truecolor: bool,
    /// The last notice-lock state the daemon reported for this session. A view,
    /// not a switch: the lock itself is the daemon's, and this exists so the
    /// footer can say how much is parked.
    pub notice_lock: crate::lock::LockView,
    /// The project file index the search and the `@` popup match against
    /// (`file_index`): one per process, walked for the cwd on demand.
    pub file_index: crate::file_index::FileIndexState,
    /// Session slot table (1..=9).
    pub slots: [Option<SessionSlot>; NUM_SLOTS],
    /// Currently active slot index (0..8).
    pub active_slot: usize,
    /// Working directory for the session.
    pub cwd: PathBuf,
    /// The `-p`/`--prompt` argv text, carried until the startup attach lands
    /// — `BgResponse::AttachFinished` sends it then.
    pub initial_prompt: Option<String>,
    /// Why the startup attach failed — `run` returns it once the loop exits
    /// (the error also sets `quit`, so a failed attach still exits fast).
    pub attach_error: Option<pled_harness_client::ClientError>,
    /// The daemon-build notice of the last `Connected` (spec §1), held until the
    /// snapshot that follows has reset the transcript, then pushed into it.
    pub daemon_notice: Option<String>,
    pub pending_attach: Option<PendingAttach>,
    pub attach_in_flight: bool,
    /// A `Resume` of a session the daemon no longer has opens a new session
    /// instead of failing (the GUI sets it; the TUI keeps failing fast on a
    /// mistyped `-s`).
    pub open_new_on_missing_session: bool,
    /// The new-session attach a reconnect-time `AttachFailed` queued under
    /// [`Self::open_new_on_missing_session`]; the frontend takes and sends it.
    pub attach_fallback: Option<pled_harness_types::Attach>,
    /// First run without a model (`state::onboarding`): the attach the daemon
    /// refused for want of one, retried with the model the picker chooses.
    pub onboarding: Option<pled_harness_types::Attach>,
    /// Last check, kept untranslated for the first-run banner and attach deduplication.
    pub config_notice_shown: ConfigCheck,
    /// The project instructions of the attached session, as the last snapshot
    /// reported them (`/instructions`).
    pub instructions: pled_harness_types::InstructionsInfo,
    /// Projects whose instruction hint or size warning was shown (`prefs.toml`
    /// `instruction_hints`), oldest first, at most [`INSTRUCTION_HINTS_CAP`].
    pub(crate) instruction_hints: Vec<String>,
    /// An attach landed: the config files are checked off the loop
    /// (`dispatch_deferred`), and the result comes back as a notice.
    pub config_check_want: bool,
    /// Whether this client was started with `--analyze-mode`. Per process, so
    /// it outlives session switches.
    pub analyze_mode: bool,
    /// Prompts queued behind a running turn of a session the user switched
    /// away from, keyed by that session; handed back when it is attached
    /// again. Capped at `NUM_SLOTS` sessions (each queue at
    /// `PROMPT_QUEUE_CAP`); the oldest stash is dropped with a toast.
    pub(crate) stashed_queues: VecDeque<(pled_harness_types::SessionId, VecDeque<String>)>,
    /// Default changes (`prefs.toml`) waiting for the event loop to write
    /// them on a blocking thread; coalesced, so it is at most one record.
    pub(crate) pending_prefs: PrefsDelta,
    /// Where `pending_prefs` goes for the blocking writer (one merged delta).
    pub prefs_outbox: PrefsOutbox,
}

impl<T: TranscriptRender, D> Deref for ClientState<T, D> {
    type Target = SessionState<T, D>;

    fn deref(&self) -> &Self::Target {
        &self.session
    }
}

impl<T: TranscriptRender, D> DerefMut for ClientState<T, D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.session
    }
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    pub fn new(config: Config, app_version: String) -> Self {
        let paths = pled_harness_config::Paths::discover();
        Self::with_paths(config, app_version, paths, true)
    }

    pub fn with_paths(
        config: Config,
        app_version: String,
        paths: pled_harness_config::Paths,
        truecolor: bool,
    ) -> Self {
        let cells = config.ui.transcript_cells;
        let prefs = pled_harness_config::load_prefs(&paths);
        let model_flags = prefs.model_flags;
        let recent_models = pickers::capped_recents(prefs.recent_models);
        let instruction_hints = instructions::capped_hints(prefs.instruction_hints);
        Self {
            config,
            plugin_status: None,
            paths,
            app_version,
            connection: Connection::Connected,
            event_connection_epoch: 0,
            event_session_epoch: 0,
            awaiting_snapshot: true,
            snapshot_rebase_allowed: false,
            reconnect_snapshot_pending: false,
            global_refresh_in_flight: false,
            global_refresh_remaining: 0,
            global_refresh_context: None,
            session: SessionState::new(cells),
            toasts: VecDeque::new(),
            models: Vec::new(),
            model_flags,
            recent_models,
            auth_providers: Vec::new(),
            transport_rate_limits: BTreeMap::new(),
            rate_limit_clock: Default::default(),
            reset: Default::default(),
            throughput: Default::default(),
            network_status: None,
            remote_status: None,
            update_status: None,
            telemetry_status: None,
            disk_usage: None,
            remote_pairing: None,
            remote_announce: false,
            remote_pair: remote::PairWait::Idle,
            telemetry_announce: false,
            update_notices: false,
            update_noticed: None,
            memory_status: None,
            sandbox_status: None,
            sandbox_dismissed: None,
            sessions: Vec::new(),
            session_list: Default::default(),
            plugins: Vec::new(),
            mcp_servers: Vec::new(),
            marketplace: Vec::new(),
            lists: crate::cache::Lists::default(),
            cache: crate::cache::DiskCache::default(),
            session_start_ms: now_ms(),
            dirty: true,
            dirty_anim: false,
            quit: false,
            mascot: transcript::MascotKind::random(),
            truecolor,
            notice_lock: crate::lock::LockView::default(),
            file_index: crate::file_index::FileIndexState::default(),
            slots: Default::default(),
            active_slot: 0,
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            initial_prompt: None,
            attach_error: None,
            daemon_notice: None,
            pending_attach: None,
            attach_in_flight: false,
            open_new_on_missing_session: false,
            attach_fallback: None,
            onboarding: None,
            config_notice_shown: Ok(Default::default()),
            instructions: Default::default(),
            instruction_hints,
            config_check_want: false,
            analyze_mode: false,
            stashed_queues: VecDeque::new(),
            pending_prefs: PrefsDelta::default(),
            prefs_outbox: PrefsOutbox::default(),
        }
    }

    pub fn is_running_bash(&self) -> bool {
        self.running_bash.is_some()
    }

    pub fn mode(&self) -> Mode {
        self.meta.as_ref().map(|m| m.mode).unwrap_or_default()
    }

    pub fn effort(&self) -> Effort {
        self.meta.as_ref().map(|m| m.effort).unwrap_or_default()
    }

    pub fn model(&self) -> Option<&ModelRoute> {
        self.meta.as_ref().map(|m| &m.model)
    }

    /// The `Request::RefreshRateLimits` to send when the active route's
    /// subscription windows are about to be shown and the copy is stale
    /// ([`rate_limit_clock`]); records the ask.
    pub fn rate_limit_refresh(
        &mut self,
        now: std::time::Instant,
    ) -> Option<pled_harness_types::Request> {
        let provider = self.model()?.provider.clone();
        self.rate_limit_clock
            .take_refresh(&provider, now)
            .then_some(pled_harness_types::Request::RefreshRateLimits { provider })
    }

    /// The `Request::ResetCredits` to send when the active route's saved usage resets
    /// are about to be shown and the copy is stale ([`reset_credits`]); records the ask.
    pub fn reset_credits_refresh(
        &mut self,
        now: std::time::Instant,
    ) -> Option<pled_harness_types::Request> {
        let provider = self.model()?.provider.clone();
        self.reset.refresh_request(&provider, now)
    }

    /// The saved usage resets of the active route's provider, when it has any to show
    /// (a ChatGPT login): the limits panel's count and nearest expiry.
    pub fn active_reset_credits(&self) -> Option<&pled_harness_types::ResetCredits> {
        let provider = &self.model()?.provider;
        self.reset.get(provider).filter(|list| list.supported)
    }

    pub fn panel_agent_target_with(&self, focused: Option<PanelTarget>) -> Option<PanelTarget> {
        focused.or_else(|| self.panel.target.clone())
    }

    pub fn agent_is_interesting_with(&self, agent: &AgentId, hooks: &impl EventHooks) -> bool {
        if agent.is_main() {
            return true;
        }
        if matches!(
            self.panel_agent_target_with(hooks.focused_panel_target()),
            Some(PanelTarget::Agent(ref id)) if id == agent
        ) {
            return true;
        }
        hooks.highlighted_agent(&self.rail).as_ref() == Some(agent)
    }

    pub fn event_is_interesting_with(&self, event: &Event, hooks: &impl EventHooks) -> bool {
        match event {
            Event::TextDelta { agent, .. } | Event::ReasoningDelta { agent, .. } => {
                self.agent_is_interesting_with(agent, hooks)
            }
            Event::ItemAdded(item) | Event::ItemUpdated(item) => {
                item.agent.is_main()
                    || self.agent_is_interesting_with(&item.agent, hooks)
                    || matches!(&item.kind, TranscriptKind::ToolCall { .. })
            }
            _ => true,
        }
    }

    /// Whether a subagent takes over the conversation column instead of
    /// splitting it. Task output always splits: it is read against the chat.
    pub fn agent_replaces_dialog_with(&self, focused: Option<PanelTarget>) -> bool {
        self.config.ui.agent_view == pled_harness_types::config::AgentView::Replace
            && matches!(
                self.panel_agent_target_with(focused),
                Some(PanelTarget::Agent(_))
            )
    }

    pub fn take_retry_batch(&mut self) -> Option<PromptBatch> {
        if self.meta.is_none()
            || !matches!(self.connection, Connection::Connected)
            || self.awaiting_snapshot
            || self.resync_want
            || self.turn_active
            || self.user_msgs_in_flight > 0
            || self.turn_boundary_pending
            || self.prompt_path_held()
        {
            return None;
        }
        self.session.take_retry_batch()
    }

    pub fn drain_pending_sequence(&mut self) -> Option<PromptBatch> {
        if self.meta.is_none()
            || !matches!(self.connection, Connection::Connected)
            || self.awaiting_snapshot
            || self.resync_want
            || self.user_msgs_in_flight > 0
            || self.turn_boundary_pending
            || self.initial_prompt.is_some()
            || self.has_retry_request()
            || self.prompt_path_held()
        {
            return None;
        }
        let sequence = self.session.take_pending_sequence()?;
        self.dirty = true;
        Some(sequence)
    }

    pub fn drain_prompt_queue(&mut self) -> Option<pled_harness_types::Request> {
        if self.meta.is_none()
            || !matches!(self.connection, Connection::Connected)
            || self.awaiting_snapshot
            || self.resync_want
            || self.turn_active
            || self.user_msgs_in_flight > 0
            || self.turn_boundary_pending
            || self.has_retry_request()
            || self.has_pending_sequence()
            || self.prompt_path_held()
        {
            return None;
        }
        if let Some(text) = self.initial_prompt.take() {
            self.dirty = true;
            return Some(pled_harness_types::Request::UserMessage {
                text,
                images: Vec::new(),
                message_id: None,
                attachments: Vec::new(),
            });
        }
        let text = self.input.prompt_queue.pop_front()?;
        self.dirty = true;
        Some(pled_harness_types::Request::UserMessage {
            text,
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
        })
    }

    pub fn cwd(&self) -> PathBuf {
        self.meta
            .as_ref()
            .map(|m| m.cwd.clone())
            .unwrap_or_else(|| self.cwd.clone())
    }

    pub fn can_load_history(&self) -> bool {
        self.transcript.has_more_history && !self.transcript.loading_history
    }

    /// A pending permission cell still sitting in the transcript — the same
    /// predicate the footer prompt and the anim tick use. A counter the
    /// transcript keeps, not a scan: this runs on every loop pass.
    pub fn has_pending_permission(&self) -> bool {
        self.transcript.pending_permissions() > 0
    }

    /// Drop a cache file (§8.2 invalidation points: plugin install/remove,
    /// MCP config change). Best-effort on a blocking thread — the next list
    /// reply rewrites the file anyway.
    pub fn invalidate_cache(&self, kind: crate::cache::ListKind) {
        let cache = self.cache.clone();
        let stem = kind.stem(&self.cwd()).into_owned();
        let schema = kind.schema();
        let invalidate = move || {
            cache.invalidate(&stem, schema);
        };
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(invalidate);
        } else {
            std::thread::spawn(invalidate);
        }
    }
}
