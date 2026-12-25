//! Root GPUI workspace view ([`Shell`]) combining topbar, sidebar, activity rail (with
//! width-driven docking and ultrawide split), transcript/empty/first-run/context/settings
//! views, composer, overlay host, and the daemon bridge foreground task.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, KeystrokeEvent, Pixels, ScrollHandle,
    SharedString, Subscription, Task, Window, point, px, size,
};
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;
use pled_harness_types::{AgentId, ToastLevel};

use crate::app::gui_prefs::{
    load_ladybug_shown, load_pinned_projects, load_rail_detail_width, load_rail_width,
};
use crate::app::{AppModel, AppUpdate, VoiceTranscriptUpdate};
use crate::composer::{Composer, ComposerCommand, ComposerEvent};
use crate::embed::Hosting;
use crate::prompts::InlineInput;
use crate::transcript::{TranscriptView, TranscriptViewEvent};
use crate::views::{
    ContextView, EmptySessionEvent, EmptySessionView, FREE_PROVIDER_ID, FirstRunEvent,
    FirstRunView, count_first_run_chat_models, pick_first_run_chat_model,
};

use super::eviction_dialog::EvictionDialog;
use super::keymap::{DoubleEscDetector, DoubleShiftDetector};
use super::layout::{
    ActiveDrawer, ActiveView, DockLayout, RAIL_DEFAULT_W_PX, RAIL_DETAIL_DEFAULT_W_PX,
    RailCollapsed, RailDetail,
};
use super::overlays::{
    ActiveOverlay, build_agent_peek_data, build_context_snapshot, build_empty_session_input,
    build_first_run_input_with_free, build_session_entries,
};
use super::rail_detail::TaskLogFilter;
use super::session_logic::FocusReturnStack;
use super::settings_pane::SettingsPane;

/// Root desktop workspace entity for `pled-harness-gui`.
pub struct Shell {
    pub(super) app: Entity<AppModel>,
    pub(super) transcript: Entity<TranscriptView>,
    pub(super) composer: Entity<Composer>,
    pub(super) empty_view: Entity<EmptySessionView>,
    pub(super) first_run: Option<Entity<FirstRunView>>,
    pub(super) first_run_free_selected: bool,
    pub(super) context_view: Option<Entity<ContextView>>,
    /// The open right-click menu of a sidebar session row.
    pub(super) session_menu: Option<Entity<super::session_menu::SessionMenu>>,
    pub(super) session_menu_sub: Option<Subscription>,
    /// Sidebar rows picked with Ctrl/Shift+click; bulk actions act on them.
    pub(super) sidebar_selection: super::sidebar_select::SidebarSelection,
    /// Where the last sidebar click landed: the Delete key's confirmation opens there.
    pub(super) sidebar_click_at: gpui::Point<Pixels>,
    /// Project folders pinned to the top of the sidebar, in pin order (`gui_prefs.json`).
    pub(super) pinned_projects: Vec<std::path::PathBuf>,
    /// When the ladybug last walked (`gui_prefs.json`), so it stays rare across restarts.
    pub(super) ladybug_shown_ms: Option<u64>,
    /// The open `Ctrl+G` go-to-message list.
    pub(super) message_jump: Option<Entity<super::message_jump::MessageJump>>,
    pub(super) message_jump_sub: Option<Subscription>,
    /// Item ids the user kept from pruning in the open context view; dropped when it closes.
    pub(super) context_kept: std::collections::HashSet<String>,
    pub(super) settings_pane: Option<Entity<SettingsPane>>,
    /// Who shows this shell: the standalone app, or a host that embeds the panel.
    pub(super) hosting: Hosting,
    pub(super) overlay: Option<ActiveOverlay>,
    pub(super) overlay_sub: Option<Subscription>,
    pub(super) eviction_dialog: Option<Entity<EvictionDialog>>,
    pub(super) eviction_sub: Option<Subscription>,
    pub(super) eviction_prior_focus: Option<FocusHandle>,
    /// The first-launch offer of the `pled` command (macOS app); `cli_offer_checked` once decided.
    pub(super) cli_dialog: Option<Entity<super::cli_dialog::CliDialog>>,
    pub(super) cli_sub: Option<Subscription>,
    pub(super) cli_prior_focus: Option<FocusHandle>,
    pub(super) cli_offer_checked: bool,
    pub(super) setup_dialog: Option<Entity<super::setup_passphrase_dialog::SetupPassphraseDialog>>,
    pub(super) setup_dialog_sub: Option<Subscription>,
    pub(super) report_dialog: Option<Entity<super::report_dialog::ReportDialog>>,
    pub(super) report_dialog_sub: Option<Subscription>,
    pub(super) focus_stack: FocusReturnStack<FocusHandle>,
    pub(super) view_sub: Option<Subscription>,
    pub(super) first_run_sub: Option<Subscription>,
    pub(super) steer_input: Entity<InlineInput>,
    pub(super) active_view: ActiveView,
    pub(super) sidebar_pref: bool,
    pub(super) rail_pref: bool,
    /// User-chosen Activity rail width (persisted in `gui_prefs.json`); clamped at layout time.
    pub(super) rail_w_pref: f32,
    /// User-chosen width of the rail's detail column when it docks beside the rail (persisted
    /// too); clamped at layout time.
    pub(super) rail_detail_w_pref: f32,
    pub(super) drawer: Option<ActiveDrawer>,
    pub(super) rail_detail: Option<RailDetail>,
    /// Rail cards the user collapsed; outlives the overview, which a detail replaces.
    pub(super) rail_collapsed: RailCollapsed,
    pub(super) task_filter: TaskLogFilter,
    pub(super) double_shift: DoubleShiftDetector,
    pub(super) double_esc: DoubleEscDetector,
    pub(super) voice_key_down_at: Option<Instant>,
    pub(super) voice_ui_task: Option<Task<()>>,
    pub(super) focus_handle: FocusHandle,
    /// The Context popover is asking to confirm spending a saved usage reset.
    pub(super) reset_confirm_armed: bool,
    pub(super) meter_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) peek_anchors: Rc<RefCell<HashMap<AgentId, Bounds<Pixels>>>>,
    pub(super) sidebar_scroll: ScrollHandle,
    pub(super) rail_scroll: ScrollHandle,
    pub(super) rail_detail_scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
    _pump_task: Option<Task<()>>,
}

impl Focusable for Shell {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Shell {
    /// Creates the root [`Shell`], wires all entity subscriptions, and starts the daemon bridge.
    pub(crate) fn new(
        app: Entity<AppModel>,
        hosting: Hosting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let uploads_dir = app.read(cx).core.paths.uploads_dir();
        let transcript = cx.new(|cx| {
            let mut view = TranscriptView::new(cx);
            view.set_uploads_dir(uploads_dir);
            view
        });
        let local_files = app.read(cx).remote().is_none();
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.set_local_files(local_files);
            composer
        });

        let empty_input = build_empty_session_input(app.read(cx));
        let empty_view = cx.new(|cx| EmptySessionView::new(empty_input, window, cx));

        let weak_steer = cx.weak_entity();
        let steer_input = cx.new(|cx| {
            InlineInput::localized(pled_harness_i18n::key!("shell-rail-steer-placeholder"), cx)
                .on_submit(move |text, window, cx| {
                    if let Some(shell) = weak_steer.upgrade() {
                        shell.update(cx, |this, cx| {
                            if let Some(RailDetail::Agent(agent_id)) = this.rail_detail.clone() {
                                let msg = text.trim().to_owned();
                                if !msg.is_empty() {
                                    this.steer_input.update(cx, |inp, cx| inp.clear(window, cx));
                                    this.app
                                        .update(cx, |app, cx| app.steer_agent(agent_id, msg, cx));
                                }
                            }
                        });
                    }
                })
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &app,
            window,
            |this, _, update: &AppUpdate, window, cx| {
                this.on_app_update(update, window, cx);
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &transcript,
            window,
            |this, _, event: &TranscriptViewEvent, window, cx| {
                this.on_transcript_event(event, window, cx);
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &ComposerEvent, window, cx| {
                this.on_composer_event(event, window, cx);
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &empty_view,
            window,
            |this, _, event: &EmptySessionEvent, window, cx| {
                this.on_empty_session_event(event, window, cx);
            },
        ));
        subscriptions.push(
            cx.observe_keystrokes(|this, _ev: &KeystrokeEvent, _window, _cx| {
                this.double_shift.on_other_key();
            }),
        );
        subscriptions.push(cx.observe_window_bounds(window, |this, window, cx| {
            let layout = this.dock_layout(window, cx);
            if layout.can_dock_sidebar && this.drawer == Some(ActiveDrawer::Sidebar) {
                this.drawer = None;
            }
            cx.notify();
        }));
        subscriptions.push(cx.on_release_in(window, |this, _, cx| {
            this.app.update(cx, |app, _| app.shutdown());
        }));

        let pump_task = match AppModel::start_bridge(app.clone(), cx) {
            Ok(task) => Some(task),
            Err(err) => {
                log::error!("failed to start daemon bridge: {err}");
                app.update(cx, |model, _| {
                    model.core.push_toast(
                        ToastLevel::Error,
                        t!("shell-toast-bridge-startup-failed"),
                        Some(err.to_string()),
                        Instant::now(),
                    );
                });
                None
            }
        };

        let rail_w_pref = load_rail_width(&app.read(cx).core.paths).unwrap_or(RAIL_DEFAULT_W_PX);
        let rail_detail_w_pref =
            load_rail_detail_width(&app.read(cx).core.paths).unwrap_or(RAIL_DETAIL_DEFAULT_W_PX);
        let pinned_projects = load_pinned_projects(&app.read(cx).core.paths);
        let ladybug_shown_ms = load_ladybug_shown(&app.read(cx).core.paths);
        // A panel in a host starts with the rail off: it is usually narrow, and the rail is a
        // toggle away.
        let rail_pref = matches!(hosting, Hosting::Standalone);
        let mut shell = Self {
            app,
            transcript,
            composer,
            empty_view,
            first_run: None,
            first_run_free_selected: false,
            context_view: None,
            session_menu: None,
            session_menu_sub: None,
            sidebar_selection: Default::default(),
            sidebar_click_at: point(px(120.0), px(120.0)),
            pinned_projects,
            ladybug_shown_ms,
            message_jump: None,
            message_jump_sub: None,
            context_kept: std::collections::HashSet::new(),
            settings_pane: None,
            hosting,
            overlay: None,
            overlay_sub: None,
            eviction_dialog: None,
            eviction_sub: None,
            eviction_prior_focus: None,
            cli_dialog: None,
            cli_sub: None,
            cli_prior_focus: None,
            cli_offer_checked: false,
            setup_dialog: None,
            setup_dialog_sub: None,
            report_dialog: None,
            report_dialog_sub: None,
            focus_stack: FocusReturnStack::default(),
            view_sub: None,
            first_run_sub: None,
            steer_input,
            active_view: ActiveView::Chat,
            sidebar_pref: true,
            rail_pref,
            rail_w_pref,
            rail_detail_w_pref,
            drawer: None,
            rail_detail: None,
            rail_collapsed: RailCollapsed::default(),
            task_filter: TaskLogFilter::All,
            double_shift: DoubleShiftDetector::default(),
            double_esc: DoubleEscDetector::default(),
            voice_key_down_at: None,
            voice_ui_task: None,
            focus_handle,
            reset_confirm_armed: false,
            meter_bounds: Rc::new(Cell::new(Bounds::new(
                point(px(900.0), px(8.0)),
                size(px(140.0), px(26.0)),
            ))),
            peek_anchors: Rc::new(RefCell::new(HashMap::new())),
            sidebar_scroll: ScrollHandle::new(),
            rail_scroll: ScrollHandle::new(),
            rail_detail_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
            _pump_task: pump_task,
        };
        shell.sync_composer_chrome(cx);
        shell.sync_composer_files(cx);
        shell.sync_composer_changed_files(cx);
        // An embedded panel never takes focus on its own: the host decides when it gets it.
        if matches!(shell.hosting, Hosting::Standalone) {
            shell.focus_composer(window, cx);
        }
        // Read once: a way to see the drawing without waiting days for it.
        if std::env::var_os(crate::ladybug::DEBUG_ENV).is_some() {
            shell
                .composer
                .update(cx, |composer, cx| composer.show_ladybug(cx));
        }
        shell
    }

    /// Whether the shell may move focus on its own. The standalone window owns focus; an embedded
    /// panel moves it only while it already holds it, so a daemon event never pulls focus out of
    /// the host's editor.
    pub(super) fn may_move_focus(&self, window: &Window, cx: &App) -> bool {
        matches!(self.hosting, Hosting::Standalone)
            || self.focus_handle.contains_focused(window, cx)
    }

    /// Puts focus in the composer, the way the host asks for it (`HarnessPanel`'s focus handle).
    pub(crate) fn take_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| {
            composer.focus(window, cx);
        });
    }

    pub(super) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_move_focus(window, cx) {
            return;
        }
        self.take_focus(window, cx);
        let handle = self.composer.read(cx).focus_handle(cx);
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let should_focus = weak.upgrade().is_some_and(|shell| {
                let s = shell.read(cx);
                s.active_view == ActiveView::Chat
                    && s.overlay.is_none()
                    && s.drawer.is_none()
                    && s.first_run.is_none()
            });
            if should_focus && !handle.is_focused(window) && window.focused(cx).is_none() {
                window.focus(&handle, cx);
            }
        });
    }

    pub(super) fn dock_layout(&self, window: &Window, cx: &App) -> DockLayout {
        let viewport_w = f32::from(crate::frame::size(window, cx).width);
        let mut layout = DockLayout::compute(
            viewport_w,
            self.sidebar_pref,
            self.rail_pref,
            self.drawer,
            self.rail_detail.is_some(),
            self.rail_w_pref,
            self.rail_detail_w_pref,
        );
        layout.rail_docked &= self.rail_available(&layout, cx);
        layout
    }

    /// Whether the activity rail can show at all: hidden in Beginner Mode; otherwise always
    /// standalone, and in a panel only when it fits.
    pub(super) fn rail_available(&self, layout: &DockLayout, cx: &App) -> bool {
        !self.app.read(cx).is_beginner_mode()
            && (matches!(self.hosting, Hosting::Standalone) || layout.rail_fits)
    }

    fn on_app_update(&mut self, update: &AppUpdate, window: &mut Window, cx: &mut Context<Self>) {
        if update.pick_folder && self.overlay.is_none() {
            self.browse_folder(window, cx);
        }
        if update.session_reset {
            self.rail_detail = None;
            self.peek_anchors.borrow_mut().clear();
            if matches!(self.overlay, Some(ActiveOverlay::AgentPeek { .. })) {
                self.close_overlay(window, cx);
            }
        }

        if update.transcript || update.session_reset {
            self.app.update(cx, |app_model, cx| {
                self.transcript.update(cx, |view, cx| {
                    view.sync_from_app(app_model, update.session_reset, window, cx);
                });
            });
        }

        if update.chrome || update.session_reset {
            self.sync_composer_chrome(cx);
        }
        if update.voice {
            self.sync_voice_ui(cx);
        }
        if let Some(tx_update) = &update.voice_transcript {
            match tx_update {
                VoiceTranscriptUpdate::Partial(text) => {
                    self.composer
                        .update(cx, |c, cx| c.apply_voice_partial(text, cx));
                }
                VoiceTranscriptUpdate::Final { text, auto_send } => {
                    self.composer
                        .update(cx, |c, cx| c.commit_voice_final(text, cx));
                    self.focus_composer(window, cx);
                    if *auto_send && !text.trim().is_empty() {
                        self.composer.update(cx, |c, cx| c.submit(window, cx));
                    }
                }
                VoiceTranscriptUpdate::Cancel => {
                    self.composer.update(cx, |c, cx| c.cancel_voice_span(cx));
                }
            }
        }
        if update.turn_completed {
            self.on_turn_completed(cx);
        }
        for text in &update.prompt_insertions {
            self.composer
                .update(cx, |composer, cx| composer.insert_text(text, cx));
        }
        if !update.prompt_insertions.is_empty() {
            self.focus_composer(window, cx);
        }
        if update.file_index || update.session_reset {
            self.sync_composer_files(cx);
        }
        if update.rail || update.session_reset {
            self.sync_composer_changed_files(cx);
        }

        if update.chrome || update.sessions || update.session_reset {
            let input = build_empty_session_input(self.app.read(cx));
            self.empty_view
                .update(cx, |view, cx| view.set_input(input, cx));
        }

        self.sync_first_run(update, window, cx);
        self.sync_full_views(update, cx);
        self.sync_active_overlay(update, cx);

        for outcome in &update.auth_save_outcomes {
            if let Some(first_run) = &self.first_run {
                first_run.update(cx, |v, cx| v.apply_auth_save_outcome(outcome, window, cx));
            }
        }

        for ui_cmd in &update.ui_commands {
            self.handle_ui_command(ui_cmd, window, cx);
        }

        if let Some(notice) = update.eviction_notice.clone()
            && self.eviction_dialog.is_none()
        {
            self.open_eviction_dialog(notice, window, cx);
        }
        self.maybe_offer_cli(window, cx);

        if update.chrome
            || update.rail
            || update.panel
            || update.sessions
            || update.toasts
            || update.onboarding_started
            || update.auth
            || update.models
            || update.voice
        {
            cx.notify();
        }
    }

    fn sync_voice_ui(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let (ui_state, recording) = {
            let app = self.app.read(cx);
            (app.voice.ui_state(now), app.voice.is_recording())
        };
        self.composer.update(cx, |composer, cx| {
            composer.set_voice_state(ui_state, cx);
        });
        if recording && self.voice_ui_task.is_none() {
            self.voice_ui_task = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                    let keep_going = this.update(cx, |shell, cx| {
                        let now = Instant::now();
                        let (is_recording, expired, ui_state) = {
                            let app = shell.app.read(cx);
                            let ui_state = app.voice.ui_state(now);
                            let max_secs = u64::from(app.core.config.voice.max_duration_secs);
                            let expired = matches!(
                                &ui_state,
                                crate::voice::VoiceUiState::Recording { elapsed_secs, .. }
                                    if *elapsed_secs >= max_secs
                            );
                            (app.voice.is_recording(), expired, ui_state)
                        };
                        if !is_recording {
                            shell.voice_ui_task = None;
                            return false;
                        }
                        if expired {
                            shell.voice_ui_task = None;
                            shell.app.update(cx, |app, cx| app.finish_voice(cx));
                            return false;
                        }
                        shell.composer.update(cx, |composer, cx| {
                            composer.set_voice_state(ui_state, cx);
                        });
                        true
                    });
                    if !matches!(keep_going, Ok(true)) {
                        break;
                    }
                }
            }));
        } else if !recording {
            self.voice_ui_task = None;
        }
    }

    pub(super) fn sync_composer_chrome(&mut self, cx: &mut Context<Self>) {
        let app = self.app.read(cx);
        let busy = app.core.session.turn_active || app.core.is_running_bash();
        // While in Fusion the chip reads "Fusion: lead · sidekick", with the pair in its tooltip.
        let fusion_tip = app.core.fusion_pick().map(crate::composer::fusion_tooltip);
        let model_label = app.core.fusion_chip().unwrap_or_else(|| {
            crate::format::format_composer_model_label(app.core.model(), &app.core.models)
        });
        let effort_label =
            crate::format::format_composer_effort_label(app.core.effort()).to_owned();
        let mode_label = app.core.mode().as_str().to_owned();
        let commands = ComposerCommand::from_app_commands();
        let queued_steers: Vec<SharedString> = app
            .core
            .session
            .input
            .prompt_queue
            .iter()
            .map(|prompt| {
                let trimmed = prompt.text.trim();
                if trimmed.is_empty() {
                    SharedString::from(t!("shell-queued-image-attachment"))
                } else {
                    SharedString::from(trimmed.to_owned())
                }
            })
            .collect();

        let (model_icon, model_promo) = crate::format::composer_model_badge(
            app.core.model(),
            &app.core.models,
            &app.core.config.providers,
        );
        let beginner = app.is_beginner_mode();
        self.composer.update(cx, |composer, cx| {
            composer.set_busy(busy, cx);
            composer.set_beginner_mode(beginner, cx);
            composer.set_model_label(model_label, cx);
            composer.set_model_badge(model_icon, model_promo, cx);
            composer.set_model_fusion_tip(fusion_tip, cx);
            composer.set_effort_label(effort_label, cx);
            composer.set_mode_label(mode_label, cx);
            composer.set_commands(commands, cx);
            composer.set_queued_steers(queued_steers, cx);
        });
    }

    fn sync_composer_files(&mut self, cx: &mut Context<Self>) {
        let app = self.app.read(cx);
        let cwd = app.core.cwd();
        let file_index = app.core.file_index.ready_for(&cwd).cloned();
        let history_file = app.core.paths.history_file();
        self.composer.update(cx, |composer, cx| {
            composer.set_file_candidates(file_index, cx);
            composer.set_shell_context(cwd, history_file, cx);
        });
    }

    fn sync_composer_changed_files(&mut self, cx: &mut Context<Self>) {
        let changed: HashSet<String> = self
            .app
            .read(cx)
            .core
            .session
            .files
            .rows
            .iter()
            .filter(|row| row.kinds.has_edit() || row.kinds.has_write() || row.has_diff)
            .map(|row| row.path.clone())
            .collect();
        self.composer.update(cx, |composer, cx| {
            composer.set_changed_files(changed, cx);
        });
    }

    fn sync_first_run(&mut self, update: &AppUpdate, window: &mut Window, cx: &mut Context<Self>) {
        let needs = self.app.read(cx).needs_first_run();
        if needs {
            let input =
                build_first_run_input_with_free(self.app.read(cx), self.first_run_free_selected);
            if let Some(view) = &self.first_run {
                if update.auth
                    || update.models
                    || update.chrome
                    || update.settings
                    || update.onboarding_started
                {
                    view.update(cx, |v, cx| v.set_input(input, cx));
                }
            } else {
                let refresh_telemetry = !input.remote && input.telemetry_enabled;
                let view = cx.new(|cx| FirstRunView::new(input, window, cx));
                let sub =
                    cx.subscribe_in(&view, window, |this, _, ev: &FirstRunEvent, window, cx| {
                        this.on_first_run_event(ev, window, cx);
                    });
                if self.overlay.is_none()
                    && self.active_view == ActiveView::Chat
                    && self.may_move_focus(window, cx)
                {
                    window.focus(&view.focus_handle(cx), cx);
                }
                self.first_run = Some(view);
                self.first_run_sub = Some(sub);
                if refresh_telemetry {
                    self.app.update(cx, |app, cx| {
                        app.dispatch_ui_action(
                            pled_harness_app::action::Action::Send(
                                pled_harness_types::Request::TelemetryStatus,
                            ),
                            cx,
                        );
                    });
                }
            }
        } else if self.first_run.is_some() {
            self.first_run = None;
            self.first_run_sub = None;
            self.first_run_free_selected = false;
            // The onboarding view owned focus; it is gone now, so hand focus to
            // the composer of the session it just started.
            if self.overlay.is_none()
                && self.active_view == ActiveView::Chat
                && self.may_move_focus(window, cx)
            {
                window.focus(&self.composer.read(cx).focus_handle(cx), cx);
            }
        }
    }

    fn on_first_run_event(
        &mut self,
        event: &FirstRunEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FirstRunEvent::ConnectProvider(provider) => {
                self.app
                    .update(cx, |app, cx| app.login_provider(provider.clone(), cx));
            }
            FirstRunEvent::SaveApiKey { provider, key } => {
                self.app.update(cx, |app, cx| {
                    app.save_provider_api_key(provider.clone(), key.clone(), cx);
                });
            }
            FirstRunEvent::SaveCustomProvider { draft, is_new } => {
                self.app.update(cx, |app, cx| {
                    app.save_custom_provider(draft.clone(), *is_new, cx);
                });
            }
            FirstRunEvent::UseFreeModels => {
                self.first_run_free_selected = true;
                let has_models =
                    count_first_run_chat_models(&self.app.read(cx).core.models, FREE_PROVIDER_ID)
                        > 0;
                if !has_models {
                    self.app.update(cx, |app, cx| app.list_models(cx));
                }
                let input = build_first_run_input_with_free(self.app.read(cx), true);
                if let Some(view) = &self.first_run {
                    view.update(cx, |v, cx| v.set_input(input, cx));
                }
            }
            FirstRunEvent::CheckProviderAuth => {
                self.app.update(cx, |app, cx| {
                    app.list_auth(cx);
                    app.list_models(cx);
                });
            }
            FirstRunEvent::ConnectCustomEndpoint => {
                self.open_settings(SettingsTab::Providers, window, cx);
            }
            FirstRunEvent::ChangeProvider => {
                if self.first_run_free_selected {
                    self.first_run_free_selected = false;
                } else {
                    self.open_settings(SettingsTab::Providers, window, cx);
                }
            }
            FirstRunEvent::SelectFolder(path) => {
                self.app.update(cx, |app, _| app.core.cwd = path.clone());
            }
            FirstRunEvent::BrowseFolder | FirstRunEvent::ChangeFolder => {
                self.browse_folder(window, cx);
            }
            // Telemetry is the host user's choice; its daemon refuses it from a paired device.
            FirstRunEvent::SetTelemetry(_) if self.app.read(cx).remote().is_some() => {
                self.app.update(cx, |app, cx| {
                    app.refuse_host_setting("telemetry.enabled", cx);
                });
            }
            FirstRunEvent::SetTelemetry(enabled) => {
                // The daemon applies the switch (id, counters); the write keeps this window's
                // config in step.
                self.app.update(cx, |app, cx| {
                    app.dispatch_ui_action(
                        pled_harness_app::action::Action::Send(
                            pled_harness_types::Request::TelemetrySetEnabled { enabled: *enabled },
                        ),
                        cx,
                    );
                    app.update_setting(
                        "telemetry.enabled",
                        pled_harness_config::toml::Value::Boolean(*enabled),
                        cx,
                    );
                });
            }
            // Like telemetry, the heartbeat is the host user's choice; the daemon picks the
            // written value up when it reloads the config.
            FirstRunEvent::SetHeartbeat(_) if self.app.read(cx).remote().is_some() => {
                self.app.update(cx, |app, cx| {
                    app.refuse_host_setting("telemetry.heartbeat", cx);
                });
            }
            FirstRunEvent::SetHeartbeat(enabled) => {
                self.app.update(cx, |app, cx| {
                    app.update_setting(
                        "telemetry.heartbeat",
                        pled_harness_config::toml::Value::Boolean(*enabled),
                        cx,
                    );
                });
            }
            FirstRunEvent::SetBeginnerMode(enabled) => {
                self.app.update(cx, |app, cx| {
                    app.update_setting(
                        "ui.beginner_mode",
                        pled_harness_config::toml::Value::Boolean(*enabled),
                        cx,
                    );
                });
            }
            FirstRunEvent::ImportSetupFile => {
                self.prompt_import_setup_file(window, cx);
            }
            FirstRunEvent::ReviewImport(_) | FirstRunEvent::OpenImport => {
                self.open_settings(SettingsTab::Providers, window, cx);
            }
            FirstRunEvent::StartSession {
                provider_id,
                folder,
            } => {
                let picked = {
                    let app = self.app.read(cx);
                    pick_first_run_chat_model(&app.core.models, provider_id, &app.core.config)
                };
                if let Some(route) = picked {
                    self.app.update(cx, |app, cx| {
                        app.complete_onboarding_session(folder.clone(), route, None, cx);
                    });
                } else {
                    self.app.update(cx, |app, cx| {
                        app.core.cwd = folder.clone();
                        app.list_models(cx);
                    });
                    self.open_model_picker(None, window, cx);
                }
            }
            FirstRunEvent::StartWithoutProvider { folder } => {
                self.app
                    .update(cx, |app, cx| app.skip_onboarding(folder.clone(), cx));
            }
            FirstRunEvent::OpenPalette => self.open_palette("", window, cx),
            FirstRunEvent::OpenShortcuts => self.open_shortcuts(window, cx),
        }
    }

    fn sync_full_views(&mut self, update: &AppUpdate, cx: &mut Context<Self>) {
        if let Some(ctx_view) = &self.context_view {
            if update.context {
                self.app
                    .update(cx, |app, cx| app.request_context_breakdown(cx));
            }
            if update.chrome || update.rail || update.session_reset {
                let snap = build_context_snapshot(self.app.read(cx), &self.context_kept);
                ctx_view.update(cx, |view, cx| view.set_snapshot(snap, cx));
            }
        }
    }

    fn sync_active_overlay(&mut self, update: &AppUpdate, cx: &mut Context<Self>) {
        let app = self.app.read(cx);
        match &self.overlay {
            Some(ActiveOverlay::ModelPicker(picker)) => {
                if update.models || update.auth || update.chrome {
                    let models = app.core.models.clone();
                    let flags = app.core.model_flags.clone();
                    let auth = app.core.auth_providers.clone();
                    let icons = super::overlays::provider_icons(app);
                    let rate_limits = app.core.transport_rate_limits.clone();
                    let recent = app.core.recent_models.clone();
                    let current = app.core.picker_model();
                    let fusion = app.core.fusion_pick().cloned();
                    let effort = app.core.effort();
                    let tokens = app.core.session.rail.usage.context_tokens;
                    let health = app.core.lists.models.clone();
                    let strict_zdr = app.core.config.privacy.zdr_only;
                    let zdr_only = strict_zdr || app.core.zdr_active();
                    picker.update(cx, |p, cx| {
                        p.set_list_health(health, cx);
                        p.set_zdr_policy(zdr_only, strict_zdr, cx);
                        p.set_models(models, cx);
                        p.set_flags(flags, cx);
                        p.set_auth_providers(auth, cx);
                        p.set_provider_icons(icons, cx);
                        p.set_transport_rate_limits(rate_limits, cx);
                        p.set_recent_models(recent, cx);
                        p.set_current_model(current, effort, cx);
                        p.set_current_fusion(fusion, cx);
                        p.set_context_tokens(tokens, cx);
                    });
                }
            }
            Some(ActiveOverlay::Sessions(switcher)) => {
                if update.sessions {
                    let entries = build_session_entries(app);
                    switcher.update(cx, |s, cx| s.set_sessions(entries, cx));
                }
            }
            Some(ActiveOverlay::AgentPeek { agent, entity }) => {
                if update.peek || update.rail {
                    if let Some(data) = build_agent_peek_data(app, agent) {
                        entity.update(cx, |peek, cx| {
                            peek.update_data(data, cx);
                        });
                    } else if let Some(info) =
                        app.core.session.rail.agents.iter().find(|a| &a.id == agent)
                    {
                        let info = info.clone();
                        let now = now_ms();
                        entity.update(cx, |peek, cx| {
                            peek.push_agent_info(info, now, cx);
                        });
                    }
                }
            }
            Some(
                ActiveOverlay::Palette(_)
                | ActiveOverlay::FolderPicker(_)
                | ActiveOverlay::Shortcuts(_)
                | ActiveOverlay::Selection(_)
                | ActiveOverlay::EffortPopover { .. }
                | ActiveOverlay::ContextPopover { .. },
            )
            | None => {}
        }
    }
}
