//! Core GUI application state ([`AppModel`]), daemon bridge, `pled-harness-app` hook adapters,
//! and bounded render caches.

pub mod auth_commands;
pub mod bridge;
pub mod commands;
mod draft_restore;
pub mod eviction;
mod file_commands;
mod file_plan;
mod file_upload;
pub mod file_viewer;
mod fold;
pub mod gui_prefs;
pub mod hooks;
mod observe;
pub mod output_viewer;
pub mod pager;
pub mod path_stats;
mod project;
mod remote;
pub mod render_cache;
pub mod session_commands;
mod setup;
mod stepping;
pub mod task_tails;
mod theme_files;
mod theme_runtime;
pub mod voice;

#[cfg(test)]
#[path = "app_tests.rs"]
mod app_tests;

#[cfg(test)]
mod telemetry_first_run_tests;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use gpui::{Context, Entity, EventEmitter, Task};
use pled_harness_app::action::Action;
use pled_harness_app::app::{AttachRequest, AttachRequestKind};
use pled_harness_app::commands::UiCommand;
use pled_harness_app::state::{CellKind, ClientState, Connection};
use pled_harness_client::{Client, ClientOptions};
use pled_harness_config::{APP_VERSION, Paths};
use pled_harness_i18n::t;
use pled_harness_types::{
    Attach, Config, RuntimeStatsReply, SessionId, ToastLevel, TranscriptKind,
};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

pub use bridge::{BridgeMsg, BridgeRuntime, DaemonBridge, MAX_PUMP_BATCH, spawn_foreground_pump};
pub use commands::{MAX_IMAGE_INPUT_BYTES, MAX_TOTAL_IMAGE_BYTES};
pub use draft_restore::RestoredDraft;
pub use eviction::{EvictionNotice, EvictionNoticeState, format_eviction_message};
pub use file_plan::{ImageSlot, plan_images, ready_images};
pub use file_viewer::{FileViewMode, FileViewer};
pub use hooks::{GuiAppHooks, GuiBg, GuiBgResponse, GuiClientState, GuiHookContext, HookEffects};
pub use observe::{is_model_unavailable_error, pick_first_run_model, provider_matches_id};
pub use output_viewer::OutputViewer;
pub use pager::{PageNav, Pager};
pub use path_stats::PathStats;
pub use render_cache::{
    CacheInvalidation, GuiRenderedDiff, GuiTranscriptRender, MAX_PEEK_ITEMS,
    MAX_PENDING_INVALIDATIONS, MAX_SESSION_STATUSES, MAX_TOOL_DETAILS_CACHE,
    MAX_TOOL_DETAILS_IN_FLIGHT, PeekTranscriptCache, SessionStatusMap, ToolDetailsCache,
    map_session_status,
};
pub use task_tails::{TaskTail, TaskTailCache, TaskTailState};
pub use voice::{VoiceReadyPayload, VoiceStartFailure, VoiceTranscriptUpdate};

use crate::GuiOptions;
use crate::overlays::sessions::SessionStatus;
use crate::remote::RemoteHost;
use crate::theme::ThemeMode;

/// Library-facing errors produced by the GUI app/bridge layer.
#[derive(Debug, thiserror::Error)]
pub enum GuiAppError {
    #[error("failed to initialize daemon bridge runtime: {0}")]
    RuntimeInit(String),
    #[error("failed to connect to Pled Harness daemon: {0}")]
    ConnectFailed(String),
    #[error("failed to persist configuration: {0}")]
    ConfigPersist(String),
    #[error("failed to open desktop window: {0}")]
    WindowOpen(String),
}

/// Live daemon metadata shown in Settings › Daemon and the sidebar footer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DaemonInfo {
    pub version: Option<String>,
    pub pid: Option<u32>,
    pub socket_path: PathBuf,
    pub log_path: PathBuf,
    pub runtime_stats: Option<RuntimeStatsReply>,
    pub connect_error: Option<String>,
}

/// Granular change flags emitted by [`AppModel`] so views notify only affected subtrees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppUpdate {
    pub transcript: bool,
    pub chrome: bool,
    pub rail: bool,
    pub panel: bool,
    pub peek: bool,
    pub sessions: bool,
    pub models: bool,
    pub auth: bool,
    pub settings: bool,
    pub toasts: bool,
    /// The themes directory or the active theme changed (the settings picker re-lists).
    pub themes: bool,
    pub file_index: bool,
    pub session_reset: bool,
    /// The visible session's context window moved (a step ended, a clear): an open context
    /// view asks the daemon for a fresh breakdown.
    pub context: bool,
    /// The visible session's main agent finished a turn normally (not interrupted or failed).
    pub turn_completed: bool,
    pub onboarding_started: bool,
    /// The shell should ask for a folder to start in (a remote host with no session yet).
    pub pick_folder: bool,
    pub eviction_notice: Option<EvictionNotice>,
    pub ui_commands: Vec<UiCommand>,
    pub prompt_insertions: Vec<String>,
    pub restored_drafts: Vec<RestoredDraft>,
    pub auth_save_outcomes: Vec<crate::views::AuthSaveOutcome>,
    pub pending_alerts: Vec<(pled_harness_app::state::AlertKind, String)>,
    pub voice: bool,
    pub voice_transcript: Option<VoiceTranscriptUpdate>,
}

impl AppUpdate {
    pub fn is_empty(&self) -> bool {
        !self.transcript
            && !self.chrome
            && !self.rail
            && !self.panel
            && !self.peek
            && !self.sessions
            && !self.models
            && !self.auth
            && !self.settings
            && !self.toasts
            && !self.themes
            && !self.file_index
            && !self.session_reset
            && !self.context
            && !self.turn_completed
            && !self.onboarding_started
            && !self.pick_folder
            && !self.voice
            && self.voice_transcript.is_none()
            && self.eviction_notice.is_none()
            && self.ui_commands.is_empty()
            && self.prompt_insertions.is_empty()
            && self.restored_drafts.is_empty()
            && self.auth_save_outcomes.is_empty()
            && self.pending_alerts.is_empty()
    }

    pub fn merge(&mut self, other: Self) {
        self.transcript |= other.transcript;
        self.chrome |= other.chrome;
        self.rail |= other.rail;
        self.panel |= other.panel;
        self.peek |= other.peek;
        self.sessions |= other.sessions;
        self.models |= other.models;
        self.auth |= other.auth;
        self.settings |= other.settings;
        self.toasts |= other.toasts;
        self.themes |= other.themes;
        self.file_index |= other.file_index;
        self.session_reset |= other.session_reset;
        self.context |= other.context;
        self.turn_completed |= other.turn_completed;
        self.onboarding_started |= other.onboarding_started;
        self.pick_folder |= other.pick_folder;
        self.voice |= other.voice;
        if other.voice_transcript.is_some() {
            self.voice_transcript = other.voice_transcript;
        }
        if self.eviction_notice.is_none() {
            self.eviction_notice = other.eviction_notice;
        }
        self.ui_commands.extend(other.ui_commands);
        self.prompt_insertions.extend(other.prompt_insertions);
        self.restored_drafts.extend(other.restored_drafts);
        self.auth_save_outcomes.extend(other.auth_save_outcomes);
        self.pending_alerts.extend(other.pending_alerts);
    }

    pub fn all() -> Self {
        Self {
            transcript: true,
            chrome: true,
            rail: true,
            panel: true,
            peek: true,
            sessions: true,
            models: true,
            auth: true,
            settings: true,
            toasts: true,
            themes: true,
            file_index: true,
            session_reset: true,
            context: true,
            turn_completed: false,
            onboarding_started: false,
            pick_folder: false,
            voice: false,
            voice_transcript: None,
            eviction_notice: None,
            ui_commands: Vec::new(),
            prompt_insertions: Vec::new(),
            restored_drafts: Vec::new(),
            auth_save_outcomes: Vec::new(),
            pending_alerts: Vec::new(),
        }
    }
}

/// Resolves the active [`ThemeMode`] from `gui.theme`.
pub fn theme_mode_for_config(config: &Config) -> ThemeMode {
    theme_mode_for_name(config.gui.theme_name())
}

/// The builtin mode a theme name stands for when no theme file of that name exists (names of
/// terminal palettes such as `nord` or `paper` still pick dark or light).
pub fn theme_mode_for_name(name: &str) -> ThemeMode {
    let lower = name.trim().to_ascii_lowercase();
    if lower.contains("light") || lower == "day" || lower == "paper" {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}

/// Root GPUI state entity wrapping `pled-harness-app`'s [`ClientState`] and daemon bridge.
pub struct AppModel {
    pub core: GuiClientState,
    pub tool_details: ToolDetailsCache,
    /// The full-output viewer a tool row's `Show all` opens in the rail.
    pub output_viewer: Option<OutputViewer>,
    /// The read-only file viewer a file link opens in the rail.
    pub file_viewer: Option<FileViewer>,
    /// What the daemon said about the paths the conversation names.
    pub path_stats: PathStats,
    /// Output tails of finished background tasks, drawn inline in their rows.
    pub task_tails: TaskTailCache,
    pub session_statuses: SessionStatusMap,
    pub peek_cache: PeekTranscriptCache,
    pub daemon_info: DaemonInfo,
    pub eviction_state: EvictionNoticeState,
    /// Live permission rules returned by `Request::ListPermissionRules` / `MutatePermissionRule`.
    pub permission_rules: Option<Vec<pled_harness_types::PermissionRuleWire>>,
    /// MCP server names with an active OAuth login flow (`LoginProgress` for `mcp:<server>`).
    pub mcp_auth_in_progress: std::collections::BTreeSet<String>,
    /// The model picker's Simple / Advanced view (`gui_prefs.json`).
    pub picker_view: crate::overlays::models::ModelPickerView,
    /// Onboarding was finished without a provider (`gui_prefs.json`): with no model the shell
    /// shows its no-model state instead of the first-run screen.
    pub onboarding_skipped: bool,
    /// Desktop voice capture & STT streaming state.
    pub voice: crate::voice::VoiceState,
    pub(crate) client: Option<Arc<Client>>,
    pub(crate) bridge: Option<DaemonBridge>,
    pub(crate) rt_handle: Handle,
    pub(crate) bg_tx: mpsc::UnboundedSender<GuiBg>,
    bg_rx_pending: Option<mpsc::UnboundedReceiver<GuiBg>>,
    client_opts: ClientOptions,
    pending_attach: Attach,
    project_root: PathBuf,
    pub(crate) resync_wake_armed: bool,
    step_pending: stepping::PendingSteps,
    shutdown_done: bool,
    pub(crate) theme_rt: theme_runtime::ThemeRuntime,
    /// The paired host this window drives; `None` for the local daemon.
    remote: Option<RemoteHost>,
    /// Tracks the last `(session, model, effort)` enforced for Beginner Mode so we never loop.
    pub(crate) last_enforced_beginner_effort: Option<(
        pled_harness_types::SessionId,
        pled_harness_types::ModelRoute,
        pled_harness_types::Effort,
    )>,
    /// Bounded queue of in-flight composer payloads keyed by `message_id` so raw image bytes
    /// and pasted-text files can be restored verbatim if upload or send fails.
    pub(crate) in_flight_drafts: std::collections::VecDeque<(String, RestoredDraft)>,
}

/// Picks the reasoning effort locked by Beginner Mode: `xhigh`, falling back to `high`,
/// or the highest supported level (or `None` when the model has no effort control).
pub fn beginner_locked_effort(
    supported: Option<&[pled_harness_types::Effort]>,
) -> Option<pled_harness_types::Effort> {
    use pled_harness_types::Effort;
    match supported {
        None => Some(Effort::XHigh),
        Some([]) => None,
        Some(levels) => {
            if levels.contains(&Effort::XHigh) {
                Some(Effort::XHigh)
            } else if levels.contains(&Effort::High) {
                Some(Effort::High)
            } else {
                levels.iter().copied().max_by_key(|e| e.rank())
            }
        }
    }
}

impl EventEmitter<AppUpdate> for AppModel {}

impl AppModel {
    /// Creates the GUI application model from CLI-provided [`GuiOptions`] and the
    /// [`BridgeRuntime`] handle driving background Tokio tasks.
    pub fn from_options(opts: GuiOptions, rt_handle: Handle) -> Self {
        let mut client_opts = opts.client;
        client_opts.frontend = Some(pled_harness_types::ClientFrontend::Gui);
        let remote = opts.remote;
        let paths = remote::window_paths(&client_opts.paths, remote.as_ref());
        // Where the transcript finds the images the daemon stored for sent messages (the first
        // init in the process wins).
        pled_harness_image::store::init(paths.images_dir());
        let socket_path = client_opts.socket_path();

        let eviction_dismissed = eviction::load_eviction_notice_dismissed(&paths);
        let mut core: GuiClientState =
            ClientState::with_paths(opts.config, opts.app_version, paths.clone());
        let project_root = opts.cwd.clone();
        core.launch_cwd = opts.cwd.clone();
        core.cwd = opts.cwd;
        core.cache = pled_harness_app::cache::DiskCache::new(paths.cache_dir.clone());
        core.connection = Connection::Connecting;
        core.initial_prompt = opts.initial_prompt;
        pled_harness_app::app::attach::queue_attach_overrides(&mut core, opts.attach_overrides);

        let daemon_info = DaemonInfo {
            version: None,
            pid: None,
            socket_path,
            log_path: paths.daemon_log(),
            runtime_stats: None,
            connect_error: None,
        };
        let (bg_tx, bg_rx) = mpsc::unbounded_channel();

        Self {
            core,
            tool_details: ToolDetailsCache::default(),
            output_viewer: None,
            file_viewer: None,
            path_stats: PathStats::default(),
            task_tails: TaskTailCache::default(),
            session_statuses: SessionStatusMap::default(),
            peek_cache: PeekTranscriptCache::default(),
            daemon_info,
            eviction_state: EvictionNoticeState::new(eviction_dismissed),
            permission_rules: None,
            mcp_auth_in_progress: std::collections::BTreeSet::new(),
            picker_view: gui_prefs::load_model_picker_view(&paths),
            onboarding_skipped: gui_prefs::load_onboarding_skipped(&paths),
            voice: crate::voice::VoiceState::Idle,
            client: None,
            bridge: None,
            rt_handle,
            bg_tx,
            bg_rx_pending: Some(bg_rx),
            client_opts,
            pending_attach: opts.attach,
            project_root,
            resync_wake_armed: false,
            step_pending: stepping::PendingSteps::default(),
            shutdown_done: false,
            theme_rt: theme_runtime::ThemeRuntime::default(),
            remote,
            last_enforced_beginner_effort: None,
            in_flight_drafts: std::collections::VecDeque::new(),
        }
    }

    /// Returns the Tokio runtime handle backing this window's daemon bridge.
    pub fn rt_handle(&self) -> Handle {
        self.rt_handle.clone()
    }

    /// Whether Beginner Mode (`ui.beginner_mode`) is enabled.
    pub fn is_beginner_mode(&self) -> bool {
        self.core.config.ui.beginner_mode
    }

    /// Sends one daemon request on the bridge runtime and resolves the reply via oneshot.
    pub fn request_daemon(
        &self,
        req: pled_harness_types::Request,
    ) -> Option<tokio::sync::oneshot::Receiver<Result<pled_harness_types::Reply, String>>> {
        let client = self.client.clone()?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt_handle.spawn(async move {
            let res = client.request(req).await.map_err(|e| e.to_string());
            let _ = tx.send(res);
        });
        Some(rx)
    }

    /// Computes the Beginner Mode locked effort for `route` using the loaded model catalog.
    pub(crate) fn beginner_effort_for_route(
        &self,
        route: &pled_harness_types::ModelRoute,
    ) -> Option<pled_harness_types::Effort> {
        let supported = self
            .core
            .models
            .iter()
            .find(|m| &m.route == route)
            .and_then(|m| m.supported_efforts.as_deref());
        beginner_locked_effort(supported)
    }

    /// Sends `Request::SetEffort` to lock reasoning effort to `xhigh` (fallback `high`) when
    /// Beginner Mode is active and the session is idle.
    pub(crate) fn enforce_beginner_effort(&mut self, update: &mut AppUpdate) {
        if !self.is_beginner_mode() || self.core.session.turn_active {
            return;
        }
        let Some(meta) = self.core.session.meta.as_ref() else {
            return;
        };
        let Some(target) = beginner_locked_effort(self.core.supported_efforts()) else {
            return;
        };
        if meta.effort == target {
            self.last_enforced_beginner_effort =
                Some((meta.id.clone(), meta.model.clone(), target));
            return;
        }
        let stamp = (meta.id.clone(), meta.model.clone(), target);
        if self.last_enforced_beginner_effort.as_ref() == Some(&stamp) {
            return;
        }
        self.last_enforced_beginner_effort = Some(stamp);
        self.dispatch_ui_action_into(
            Action::Send(pled_harness_types::Request::SetEffort { effort: target }),
            update,
        );
    }

    /// Creates the GUI application model from `config`, `paths`, initial working directory,
    /// and a Tokio runtime [`Handle`].
    pub fn new(config: Config, paths: Paths, cwd: PathBuf, rt_handle: Handle) -> Self {
        let mut client = ClientOptions::new(paths, APP_VERSION);
        client.exe = std::env::current_exe().ok();
        Self::from_options(
            GuiOptions {
                client,
                config,
                attach: Attach::Latest { cwd: cwd.clone() },
                attach_overrides: Vec::new(),
                initial_prompt: None,
                cwd,
                app_version: APP_VERSION.to_owned(),
                remote: None,
                pair_code: None,
            },
            rt_handle,
        )
    }

    /// Starts the daemon bridge task on the shared [`BridgeRuntime`] and returns the ONE
    /// foreground GPUI pump task.
    pub fn start_bridge(entity: Entity<Self>, cx: &mut gpui::App) -> Result<Task<()>, GuiAppError> {
        let (rt_handle, opts, remote, bg_rx, cache, load_ctx, bg_tx) =
            entity.update(cx, |this, _| {
                let rt_handle = this.rt_handle.clone();
                let opts = this.client_opts.clone();
                let remote = this.remote.clone();
                let bg_rx = this.bg_rx_pending.take();
                let cache = this.core.cache.clone();
                let load_ctx = pled_harness_app::cache::LoadCtx {
                    mcp_sig: pled_harness_app::cache::mcp_sig(&this.core.config),
                    marketplace_source: this.core.config.plugins.marketplace.clone(),
                };
                (
                    rt_handle,
                    opts,
                    remote,
                    bg_rx,
                    cache,
                    load_ctx,
                    this.bg_tx.clone(),
                )
            });

        let Some(bg_rx) = bg_rx else {
            return Err(GuiAppError::RuntimeInit(
                "daemon bridge already started".to_owned(),
            ));
        };

        let (bridge, ui_rx) = DaemonBridge::start(rt_handle.clone(), opts, remote, bg_rx);

        rt_handle.spawn_blocking(move || {
            let load = pled_harness_app::cache::startup_load(&cache, &load_ctx);
            let _ = bg_tx.send(GuiBg::Frontend(GuiBgResponse::StartupCacheLoaded {
                snapshot: load.snapshot,
            }));
        });

        entity.update(cx, |this, _| {
            this.bridge = Some(bridge);
        });

        Ok(spawn_foreground_pump(entity, ui_rx, cx))
    }

    /// Flushes preferences and shuts down the daemon bridge thread cleanly.
    pub fn shutdown(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        self.abort_voice_capture_on_shutdown();
        if let Some(delta) = self.core.take_prefs_write() {
            self.core.prefs_outbox.post(delta);
        }
        self.core.prefs_outbox.flush(&self.core.paths);
        self.client = None;
        if let Some(mut bridge) = self.bridge.take() {
            bridge.shutdown();
        }
    }

    /// Returns `true` when the app should display [`crate::views::FirstRunView`].
    pub fn needs_first_run(&self) -> bool {
        if self.core.onboarding.is_some() {
            return !self.onboarding_skipped;
        }
        if let Some(meta) = &self.core.session.meta {
            return meta.model.model.trim().is_empty()
                && self.core.session.transcript.cells.is_empty();
        }
        false
    }

    /// Returns `true` while there is no session because no model is configured, whether the
    /// first-run screen is up or was skipped. Nothing can be sent to the agent then.
    pub fn awaiting_model(&self) -> bool {
        self.core.onboarding.is_some() || self.needs_first_run()
    }

    /// Returns `true` when the current session is attached and has no transcript items yet.
    pub fn is_empty_session(&self) -> bool {
        !self.needs_first_run()
            && self.core.session.transcript.cells.is_empty()
            && !self.core.session.turn_active
    }

    /// Returns the live badge status for `session_id`, factoring in active attached session state.
    pub fn session_status(&self, session_id: &SessionId) -> SessionStatus {
        if self
            .core
            .session
            .meta
            .as_ref()
            .is_some_and(|meta| &meta.id == session_id)
        {
            if !self.core.session.questions.is_empty()
                || self
                    .core
                    .session
                    .transcript
                    .cells
                    .iter()
                    .any(|cell| matches!(cell.kind, CellKind::Item(TranscriptKind::Permission(_))))
            {
                return SessionStatus::WaitingForInput;
            }
            // Background tasks alone do not make a session "running": they can
            // live for hours and the running badge animates.
            if self.core.session.turn_active || self.core.session.rail.has_live_agents() {
                return SessionStatus::Running;
            }
        }
        self.session_statuses.get(session_id)
    }

    pub(crate) fn hook_context(&self) -> GuiHookContext {
        GuiHookContext {
            focused_panel_target: self.core.session.panel.target.clone(),
            highlighted_agent: self.peek_cache.agent().cloned(),
        }
    }

    /// Folds a bounded batch of [`BridgeMsg`] items on the GPUI foreground thread and emits
    /// one merged [`AppUpdate`] if anything changed.
    pub fn apply_bridge_batch(&mut self, batch: Vec<BridgeMsg>, cx: &mut Context<Self>) {
        let rt = self.rt_handle.clone();
        let _in_runtime = rt.enter();
        let mut update = AppUpdate::default();
        let now = Instant::now();

        for msg in batch {
            match msg {
                BridgeMsg::Connected { client } => {
                    self.daemon_info.connect_error = None;
                    self.client = Some(client);
                    self.begin_initial_attach();
                    update.chrome = true;
                    update.settings = true;
                }
                BridgeMsg::ConnectFailed(reason) => {
                    self.daemon_info.connect_error = Some(reason.clone());
                    self.core.connection = Connection::Disconnected {
                        reason: reason.clone(),
                    };
                    self.core.push_toast(
                        ToastLevel::Error,
                        t!("shell-toast-daemon-connect-failed"),
                        Some(reason),
                        now,
                    );
                    update.chrome = true;
                    update.settings = true;
                    update.toasts = true;
                }
                BridgeMsg::ClientEvent(ev) => {
                    self.fold_client_event(ev, now, &mut update);
                }
                BridgeMsg::Bg(bg) => {
                    self.fold_bg_response(*bg, now, &mut update, cx);
                }
                BridgeMsg::ResyncDue => {
                    self.resync_wake_armed = false;
                    self.maybe_dispatch_resync(now, &mut update);
                }
            }
        }

        self.core.tick_phase(now);
        self.flush_prefs_write();
        self.maybe_arm_resync_wake(now);

        if !update.is_empty() {
            cx.emit(update);
            cx.notify();
        }
    }

    fn begin_initial_attach(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if self.find_remote_start(&client) {
            return;
        }
        let attach = self.pending_attach.clone();
        let context = self.core.begin_attach(attach.clone());
        let request_client_context = client.event_context();
        let next_epoch = request_client_context.session_epoch.wrapping_add(1);
        let Some(token) = self.core.set_pending_attach_client_epoch(next_epoch) else {
            return;
        };
        if let Some(signal) = self.core.pending_attach_epoch_signal() {
            signal.store(next_epoch, Ordering::Release);
        }
        hooks::spawn_attach_request(
            &mut self.core,
            &client,
            &self.bg_tx,
            AttachRequest {
                context,
                token,
                request_client_context,
                attach,
                kind: AttachRequestKind::Attach,
                timing_started: Some(Instant::now()),
            },
        );
    }

    /// Runs a single `pled-harness-app` [`Action`] on the bridge runtime and emits an [`AppUpdate`].
    pub(crate) fn dispatch_ui_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let mut update = AppUpdate::default();
        self.dispatch_ui_action_into(action, &mut update);
        if !update.is_empty() {
            cx.emit(update);
            cx.notify();
        }
    }

    pub(crate) fn dispatch_ui_action_into(&mut self, action: Action, update: &mut AppUpdate) {
        // `pled-harness-app` spawns its replies with `tokio::spawn`: they must land on our runtime even
        // when the host never entered it on the UI thread.
        let rt = self.rt_handle.clone();
        let _in_runtime = rt.enter();
        let Some(client) = self.client.clone() else {
            return;
        };
        let ctx = self.hook_context();
        let effects = hooks::dispatch_action(action, &mut self.core, &client, &self.bg_tx, ctx);
        self.apply_hook_effects(effects, update);
    }
}
