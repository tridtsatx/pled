//! GPUI keyboard action handlers and modal overlay lifecycle for [`Shell`].

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, FocusHandle, KeyDownEvent, KeyUpEvent, Subscription, Window, point, px,
    size,
};
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;
use pled_harness_types::{AgentId, ToastLevel, VoiceInputMode};

use crate::app::{AppUpdate, EvictionNotice};
use crate::overlays::models::{ModelPicker, ModelPickerEvent, ModelUseFor};
use crate::overlays::palette::{CommandPalette, CommandPaletteEvent};
use crate::overlays::paste_editor::{PasteEditorEvent, PasteEditorOverlay};
use crate::overlays::peek::{AgentPeek, AgentPeekEvent};
use crate::overlays::prompt_history::{
    MAX_PROMPT_HISTORY_ENTRIES, PromptHistoryEvent, PromptHistoryOverlay,
};
use crate::overlays::sessions::{SessionSwitcher, SessionSwitcherEvent};
use crate::overlays::shortcuts::{ShortcutsSheet, ShortcutsSheetEvent};
use crate::views::pick_first_run_chat_model;
use crate::voice::VoiceTrigger;

use super::eviction_dialog::{EvictionDialog, EvictionDialogEvent};
use super::keymap::{
    CycleEffort, CycleMode, EscapeOutcome, NewSession, OpenContextView, OpenModelPicker,
    OpenPalette, OpenSessions, OpenSettings, OpenShortcuts, OpenUsage, Quit, StopOrEscape,
    ToggleLastTool, ToggleRail, ToggleSidebar, ToggleVoice,
};
use super::rail_find::{RailFindKeyAction, handle_rail_find_key};

const VOICE_HOLD_THRESHOLD_MS: u64 = 350;
use super::layout::{ActiveDrawer, ActiveView, RailDetail};
use super::overlays::{
    ActiveOverlay, apply_session_spoilers, build_agent_peek_data, build_palette_items,
    build_session_entries, mask_spoilered_palette_items,
};
use super::root::Shell;
use super::session_logic::{NewSessionAction, decide_new_session_action};

impl Shell {
    pub(super) fn on_open_palette(
        &mut self,
        _: &OpenPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.overlay, Some(ActiveOverlay::Palette(_))) {
            self.close_overlay(window, cx);
        } else {
            self.open_palette("", window, cx);
        }
    }

    pub(super) fn on_open_model_picker(
        &mut self,
        _: &OpenModelPicker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.overlay, Some(ActiveOverlay::ModelPicker(_))) {
            self.close_overlay(window, cx);
        } else {
            self.open_model_picker(None, window, cx);
        }
    }

    pub(super) fn on_open_sessions(
        &mut self,
        _: &OpenSessions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.overlay, Some(ActiveOverlay::Sessions(_))) {
            self.close_overlay(window, cx);
        } else {
            self.open_sessions(window, cx);
        }
    }

    pub(super) fn on_new_session(
        &mut self,
        _: &NewSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trigger_new_session(window, cx);
    }

    pub(super) fn on_open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_view == ActiveView::Settings {
            self.close_full_view(window, cx);
        } else {
            self.open_settings(SettingsTab::Appearance, window, cx);
        }
    }

    pub(super) fn on_open_context(
        &mut self,
        _: &OpenContextView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app.read(cx).is_beginner_mode() {
            return;
        }
        if self.active_view == ActiveView::Context {
            self.close_full_view(window, cx);
        } else {
            self.open_context_view(window, cx);
        }
    }

    pub(super) fn on_open_usage(
        &mut self,
        _: &OpenUsage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_view == ActiveView::Usage {
            self.close_full_view(window, cx);
        } else {
            self.open_usage_view(window, cx);
        }
    }

    pub(super) fn on_open_shortcuts(
        &mut self,
        _: &OpenShortcuts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.overlay, Some(ActiveOverlay::Shortcuts(_))) {
            self.close_overlay(window, cx);
        } else {
            self.open_shortcuts(window, cx);
        }
    }

    pub(super) fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_sidebar_inner(window, cx);
    }

    pub(super) fn on_toggle_rail(
        &mut self,
        _: &ToggleRail,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_rail_inner(cx);
    }

    pub(super) fn on_cycle_mode(
        &mut self,
        _: &CycleMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app.read(cx).is_beginner_mode() {
            return;
        }
        self.app.update(cx, |app, cx| app.cycle_mode(cx));
    }

    pub(super) fn on_cycle_effort(
        &mut self,
        _: &CycleEffort,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app.read(cx).is_beginner_mode() {
            return;
        }
        self.app.update(cx, |app, cx| app.cycle_effort(cx));
    }

    pub(super) fn on_toggle_voice(
        &mut self,
        _: &ToggleVoice,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_voice_input(VoiceTrigger::KeyTap, cx);
    }

    pub(super) fn toggle_voice_input(&mut self, trigger: VoiceTrigger, cx: &mut Context<Self>) {
        let (is_idle, is_recording, is_connecting) = {
            let app = self.app.read(cx);
            (
                app.voice.is_idle(),
                app.voice.is_recording(),
                app.voice.is_connecting(),
            )
        };
        if is_recording {
            self.voice_key_down_at = None;
            self.app.update(cx, |app, cx| app.finish_voice(cx));
        } else if is_connecting {
            self.voice_key_down_at = None;
            self.app.update(cx, |app, cx| app.cancel_voice(cx));
        } else if is_idle {
            self.app.update(cx, |app, cx| app.start_voice(trigger, cx));
        }
    }

    pub(super) fn capture_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        // Capture phase runs before Composer/TextInput call `stop_propagation()`, so chords like
        // Shift+Left or Shift+Tab taint an in-flight Shift tap and clear stale double-Esc arming.
        self.double_shift.on_other_key();
        if !ks.key.eq_ignore_ascii_case("escape") {
            self.reset_escape_arming(cx);
        }
        if self.overlay.is_none()
            && self.rail_detail.is_some()
            && self.rail_detail_focus.contains_focused(window, cx)
        {
            let key = ks.key.to_ascii_lowercase();
            let secondary = ks.modifiers.control || ks.modifiers.platform;
            match handle_rail_find_key(
                self.rail_find.is_open(),
                &key,
                ks.modifiers.shift,
                secondary,
            ) {
                RailFindKeyAction::Open => {
                    self.open_rail_find(window, cx);
                    cx.stop_propagation();
                    return;
                }
                RailFindKeyAction::Next => {
                    self.step_rail_find(1, window, cx);
                    cx.stop_propagation();
                    return;
                }
                RailFindKeyAction::Prev => {
                    self.step_rail_find(-1, window, cx);
                    cx.stop_propagation();
                    return;
                }
                RailFindKeyAction::Close => {
                    self.close_rail_find(window, cx);
                    cx.stop_propagation();
                    return;
                }
                RailFindKeyAction::Ignore => {}
            }
        }
        let is_alt_v = ks.key.eq_ignore_ascii_case("v")
            && ks.modifiers.alt
            && !ks.modifiers.control
            && !ks.modifiers.platform
            && !ks.modifiers.shift;
        if !is_alt_v {
            return;
        }
        let voice_active = self.app.read(cx).voice.is_active();
        let can_start = self.active_view == ActiveView::Chat
            && self.first_run.is_none()
            && self.overlay.is_none();
        if !voice_active && !can_start {
            return;
        }
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        let (input_mode, is_idle, is_recording, is_connecting) = {
            let app = self.app.read(cx);
            (
                app.core.config.voice.input_mode,
                app.voice.is_idle(),
                app.voice.is_recording(),
                app.voice.is_connecting(),
            )
        };
        if is_recording {
            if input_mode != VoiceInputMode::Hold {
                self.voice_key_down_at = None;
                self.app.update(cx, |app, cx| app.finish_voice(cx));
            }
        } else if is_connecting {
            self.voice_key_down_at = None;
            self.app.update(cx, |app, cx| app.cancel_voice(cx));
        } else if is_idle {
            self.voice_key_down_at = Some(Instant::now());
            let trigger = if input_mode == VoiceInputMode::Hold {
                VoiceTrigger::KeyHold
            } else {
                VoiceTrigger::KeyTap
            };
            self.app.update(cx, |app, cx| app.start_voice(trigger, cx));
        }
    }

    pub(super) fn handle_root_key_up(
        &mut self,
        event: &KeyUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.voice_key_down_at.is_some()
            && (event.keystroke.key.eq_ignore_ascii_case("v") || !event.keystroke.modifiers.alt)
        {
            self.release_voice_hotkey(cx);
        }
    }

    pub(super) fn release_voice_hotkey(&mut self, cx: &mut Context<Self>) {
        let Some(pressed_at) = self.voice_key_down_at.take() else {
            return;
        };
        let input_mode = self.app.read(cx).core.config.voice.input_mode;
        let should_finish = input_mode == VoiceInputMode::Hold
            || (input_mode == VoiceInputMode::Both
                && pressed_at.elapsed() >= Duration::from_millis(VOICE_HOLD_THRESHOLD_MS));
        if should_finish {
            self.app.update(cx, |app, cx| app.finish_voice(cx));
        }
    }

    pub(super) fn on_toggle_last_tool(
        &mut self,
        _: &ToggleLastTool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transcript
            .update(cx, |view, cx| view.toggle_last_tool(cx));
    }

    fn reset_escape_arming(&mut self, cx: &mut Context<Self>) {
        self.double_esc.reset();
        self.composer.update(cx, |c, cx| c.set_esc_armed(false, cx));
    }

    pub(super) fn handle_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            if self.handle_escape(window, cx) {
                cx.stop_propagation();
            }
        } else {
            self.reset_escape_arming(cx);
            // Only with the shell itself focused: in a text field Delete is the field's.
            let delete = matches!(event.keystroke.key.as_str(), "delete" | "backspace")
                && !event.keystroke.modifiers.modified();
            if delete && !self.sidebar_selection.is_empty() && self.focus_handle.is_focused(window)
            {
                self.delete_selected_sessions(window, cx);
                cx.stop_propagation();
            }
        }
    }

    pub(super) fn on_stop_or_escape(
        &mut self,
        _: &StopOrEscape,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.handle_escape(window, cx);
    }

    fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if matches!(
            self.overlay,
            Some(ActiveOverlay::PasteEditor(_) | ActiveOverlay::PromptHistory(_))
        ) {
            self.close_overlay(window, cx);
            self.reset_escape_arming(cx);
            return true;
        }
        if self.report_dialog.is_some() {
            self.close_report_dialog(window, cx);
            self.reset_escape_arming(cx);
            return true;
        }
        if self.setup_dialog.is_some() {
            self.close_setup_passphrase_dialog(window, cx);
            self.reset_escape_arming(cx);
            return true;
        }
        if self.eviction_dialog.is_some() {
            self.close_eviction_dialog(false, false, window, cx);
            self.reset_escape_arming(cx);
            return true;
        }
        if let Some(cli) = &self.cli_dialog {
            if cli.read(cx).can_close_on_escape() {
                self.close_cli_dialog(window, cx);
                self.reset_escape_arming(cx);
            }
            return true;
        }
        if self.session_menu.is_some() {
            self.session_menu = None;
            self.session_menu_sub = None;
            self.focus_active_surface(window, cx);
            self.reset_escape_arming(cx);
            cx.notify();
            return true;
        }
        if self.message_jump.is_some() {
            self.message_jump = None;
            self.message_jump_sub = None;
            self.focus_active_surface(window, cx);
            self.reset_escape_arming(cx);
            cx.notify();
            return true;
        }
        if self.app.read(cx).voice.is_active() {
            self.voice_key_down_at = None;
            self.app.update(cx, |app, cx| app.cancel_voice(cx));
            self.reset_escape_arming(cx);
            return true;
        }
        let mut dismissed = false;
        if self.overlay.is_some() {
            self.close_overlay(window, cx);
            dismissed = true;
        }
        if !dismissed {
            dismissed = self
                .transcript
                .update(cx, |t, cx| t.close_lightbox_if_open(window, cx));
        }
        if !dismissed {
            dismissed = self
                .composer
                .update(cx, |c, cx| c.close_lightbox_if_open(window, cx));
        }
        if !dismissed && self.transcript.read(cx).is_find_open() {
            self.transcript.update(cx, |t, cx| t.close_find(window, cx));
            self.focus_composer(window, cx);
            dismissed = true;
        }
        if !dismissed {
            dismissed = self.composer.update(cx, |c, cx| c.dismiss_menu_if_open(cx));
        }
        if !dismissed && !self.sidebar_selection.is_empty() {
            self.sidebar_selection.clear();
            cx.notify();
            dismissed = true;
        }
        if !dismissed && self.rail_find.is_open() {
            self.close_rail_find(window, cx);
            dismissed = true;
        }
        if !dismissed && self.rail_detail.is_some() {
            self.close_rail_detail(window, cx);
            dismissed = true;
        }
        if !dismissed && self.drawer.take().is_some() {
            self.focus_active_surface(window, cx);
            cx.notify();
            dismissed = true;
        }
        if !dismissed && self.active_view != ActiveView::Chat {
            self.close_full_view(window, cx);
            dismissed = true;
        }
        if !dismissed && self.app.update(cx, |app, cx| app.dismiss_top_toast(cx)) {
            cx.notify();
            dismissed = true;
        }
        if dismissed {
            self.reset_escape_arming(cx);
            return true;
        }
        let running = {
            let app = self.app.read(cx);
            app.core.session.turn_active || app.core.is_running_bash()
        };
        match self.double_esc.on_escape(running, Instant::now()) {
            EscapeOutcome::Ignored => {
                self.composer.update(cx, |c, cx| c.set_esc_armed(false, cx));
                false
            }
            EscapeOutcome::Armed => {
                self.composer.update(cx, |c, cx| c.set_esc_armed(true, cx));
                cx.notify();
                true
            }
            EscapeOutcome::StopTurn => {
                self.composer.update(cx, |c, cx| c.set_esc_armed(false, cx));
                self.app.update(cx, |app, cx| app.interrupt(cx));
                true
            }
        }
    }

    pub(super) fn on_quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        self.app.update(cx, |app, _| app.shutdown());
        cx.quit();
    }

    pub(super) fn toggle_sidebar_inner(&mut self, window: &Window, cx: &mut Context<Self>) {
        let layout = self.dock_layout(window, cx);
        if layout.can_dock_sidebar {
            self.sidebar_pref = !self.sidebar_pref;
            self.drawer = None;
        } else {
            self.drawer = if self.drawer == Some(ActiveDrawer::Sidebar) {
                None
            } else {
                Some(ActiveDrawer::Sidebar)
            };
        }
        cx.notify();
    }

    pub(super) fn toggle_rail_inner(&mut self, cx: &mut Context<Self>) {
        if self.app.read(cx).is_beginner_mode() {
            return;
        }
        self.rail_pref = !self.rail_pref;
        if self.rail_pref {
            // The rail's Context card shows the subscription windows.
            self.refresh_rate_limits_if_stale(cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_context_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.read(cx).is_beginner_mode() {
            return;
        }
        if matches!(self.overlay, Some(ActiveOverlay::ContextPopover { .. })) {
            self.close_overlay(window, cx);
        } else {
            self.refresh_rate_limits_if_stale(cx);
            let prior = self.capture_pre_overlay_focus(window, cx);
            self.set_overlay(
                ActiveOverlay::ContextPopover {
                    anchor: self.meter_bounds.get(),
                },
                None,
                prior,
                cx,
            );
        }
    }

    pub(super) fn trigger_new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A remote window with no session yet has no folder on the host to start in.
        let app = self.app.read(cx);
        if app.remote().is_some() && app.core.session.meta.is_none() {
            self.browse_folder(window, cx);
            return;
        }
        self.new_session_in(None, window, cx);
    }

    /// A new session in `dir` (the current project when `None`), reusing an empty session
    /// already open there.
    pub(super) fn new_session_in(
        &mut self,
        dir: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A remote host's folder is not on this disk; its daemon is the one to open it.
        let local = self.app.read(cx).remote().is_none();
        if let Some(dir) = dir.as_ref().filter(|dir| local && !dir.is_dir()) {
            self.app.update(cx, |app, cx| {
                app.core.push_toast(
                    ToastLevel::Error,
                    t!("shell-toast-not-a-folder"),
                    Some(dir.display().to_string()),
                    std::time::Instant::now(),
                );
                cx.emit(AppUpdate {
                    toasts: true,
                    chrome: true,
                    ..AppUpdate::default()
                });
                cx.notify();
            });
            return;
        }
        self.close_overlay(window, cx);
        self.drawer = None;
        if self.active_view != ActiveView::Chat {
            self.close_full_view(window, cx);
        }
        if let Some(first_run) = &self.first_run {
            if let Some(dir) = dir {
                // Onboarding has no session to open: the folder is where the first one starts.
                self.app.update(cx, |app, _| app.core.cwd = dir.clone());
                first_run.update(cx, |view, cx| view.set_selected_folder(Some(dir), cx));
                cx.notify();
                return;
            }
            let input = first_run.read(cx).input().clone();
            let folder = input
                .selected_folder
                .unwrap_or_else(|| self.app.read(cx).core.cwd());
            if let Some(prov) = input.selected_provider {
                let picked = {
                    let app = self.app.read(cx);
                    pick_first_run_chat_model(&app.core.models, &prov.id, &app.core.config)
                };
                if let Some(route) = picked {
                    self.app.update(cx, |app, cx| {
                        app.complete_onboarding_session(folder, route, None, cx)
                    });
                    cx.notify();
                    return;
                }
                self.app.update(cx, |app, cx| app.list_models(cx));
            }
            self.open_model_picker(None, window, cx);
            cx.notify();
            return;
        }
        let target_dir = match dir {
            Some(explicit) => explicit,
            None if local => {
                let resolved = self.app.read(cx).core.default_new_session_cwd();
                if !resolved.is_dir() {
                    self.app.update(cx, |app, cx| {
                        app.core.push_toast(
                            ToastLevel::Error,
                            t!("shell-toast-not-a-folder"),
                            Some(resolved.display().to_string()),
                            std::time::Instant::now(),
                        );
                        cx.emit(AppUpdate {
                            toasts: true,
                            chrome: true,
                            ..AppUpdate::default()
                        });
                        cx.notify();
                    });
                    return;
                }
                resolved
            }
            None => self.app.read(cx).core.cwd(),
        };
        let action = {
            let app = self.app.read(cx);
            let transcript_empty =
                app.core.session.transcript.cells.is_empty() && self.transcript.read(cx).is_empty();
            decide_new_session_action(
                app.core.session.meta.as_ref(),
                transcript_empty,
                app.core.session.turn_active,
                &app.core.sessions,
                &target_dir,
                |id| app.session_status(id),
            )
        };
        match action {
            NewSessionAction::StayOnCurrent => {}
            NewSessionAction::SwitchTo(id) => {
                self.app
                    .update(cx, |app, cx| app.reuse_empty_session(id, target_dir, cx));
            }
            NewSessionAction::CreateNew => {
                self.app
                    .update(cx, |app, cx| app.new_session(Some(target_dir), None, cx));
            }
        }
        self.focus_composer(window, cx);
        cx.notify();
    }

    pub(super) fn open_palette(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prior = self.capture_pre_overlay_focus(window, cx);
        self.app.update(cx, |app, _| app.ensure_file_index());
        let mut items = build_palette_items(self.app.read(cx));
        mask_spoilered_palette_items(&mut items, &self.session_spoilers);
        items.extend(self.connect_remote_palette_item());
        let palette = cx.new(|cx| CommandPalette::with_query(items, query, window, cx));
        let sub = cx.subscribe_in(
            &palette,
            window,
            |this, _, ev: &CommandPaletteEvent, window, cx| match ev {
                CommandPaletteEvent::Selected(id) => {
                    let chosen = id.to_string();
                    this.close_overlay(window, cx);
                    this.handle_palette_item(&chosen, window, cx);
                }
                CommandPaletteEvent::Closed => this.close_overlay(window, cx),
            },
        );
        self.set_overlay(ActiveOverlay::Palette(palette), Some(sub), prior, cx);
    }

    pub(super) fn open_model_picker(
        &mut self,
        initial_query: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_model_picker_for_kind(initial_query, None, window, cx);
    }

    pub(super) fn open_model_picker_for_kind(
        &mut self,
        initial_query: Option<String>,
        initial_kind: Option<pled_harness_types::ModelKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prior = self.capture_pre_overlay_focus(window, cx);
        self.app.update(cx, |app, cx| {
            if app.core.models.is_empty() {
                app.list_models(cx);
            }
            if app.core.auth_providers.is_empty() {
                app.list_auth(cx);
            }
        });
        let input = super::overlays::build_model_picker_input_with_kind(
            self.app.read(cx),
            initial_query,
            initial_kind,
        );
        let picker = cx.new(|cx| ModelPicker::new(input, window, cx));
        let sub = cx.subscribe_in(
            &picker,
            window,
            |this, _, ev: &ModelPickerEvent, window, cx| match ev {
                ModelPickerEvent::Apply {
                    route,
                    effort,
                    use_for,
                } => {
                    this.close_overlay(window, cx);
                    if *use_for == ModelUseFor::Voice {
                        this.app.update(cx, |app, cx| {
                            app.apply_model_selection(route.clone(), None, ModelUseFor::Voice, cx);
                        });
                    } else if let Some(first_run) = &this.first_run {
                        let folder = first_run
                            .read(cx)
                            .input()
                            .selected_folder
                            .clone()
                            .unwrap_or_else(|| this.app.read(cx).core.cwd());
                        this.app.update(cx, |app, cx| {
                            app.complete_onboarding_session(folder, route.clone(), None, cx);
                        });
                    } else {
                        this.app.update(cx, |app, cx| {
                            app.apply_model_selection(route.clone(), *effort, *use_for, cx);
                        });
                    }
                    if this.active_view == ActiveView::Chat && this.first_run.is_none() {
                        this.focus_composer(window, cx);
                    }
                }
                ModelPickerEvent::ApplyFusion(choice) => {
                    this.close_overlay(window, cx);
                    if let Some(first_run) = &this.first_run {
                        // No session yet: it starts on the lead and goes into Fusion
                        // with the chosen pair as soon as it exists.
                        if let Some(lead) = choice.lead.clone() {
                            let folder = first_run
                                .read(cx)
                                .input()
                                .selected_folder
                                .clone()
                                .unwrap_or_else(|| this.app.read(cx).core.cwd());
                            this.app.update(cx, |app, cx| {
                                app.complete_onboarding_session(
                                    folder,
                                    lead,
                                    Some(choice.clone()),
                                    cx,
                                );
                            });
                        }
                    } else {
                        this.app.update(cx, |app, cx| {
                            app.apply_fusion_selection(choice.clone(), cx);
                        });
                    }
                    if this.active_view == ActiveView::Chat && this.first_run.is_none() {
                        this.focus_composer(window, cx);
                    }
                }
                ModelPickerEvent::TurnOffFusion => {
                    this.close_overlay(window, cx);
                    this.app.update(cx, |app, cx| app.turn_off_fusion(cx));
                    if this.active_view == ActiveView::Chat && this.first_run.is_none() {
                        this.focus_composer(window, cx);
                    }
                }
                ModelPickerEvent::ToggleFavourite { route, favorite } => {
                    this.app.update(cx, |app, cx| {
                        app.toggle_model_favorite(route.clone(), *favorite, cx);
                    });
                }
                ModelPickerEvent::Retry => {
                    this.app.update(cx, |app, cx| app.list_models(cx));
                }
                ModelPickerEvent::Refresh => {
                    this.app.update(cx, |app, cx| app.refresh_models(cx));
                }
                ModelPickerEvent::OpenProviderSettings => {
                    this.close_overlay(window, cx);
                    this.open_settings(SettingsTab::Providers, window, cx);
                }
                ModelPickerEvent::EditProfiles => {
                    this.close_overlay(window, cx);
                    this.open_settings(SettingsTab::Model, window, cx);
                    // The editor of the session model's tier; a host-owned settings window
                    // opens on the Model page with the cards.
                    let app = this.app.read(cx);
                    let tier = app
                        .core
                        .model()
                        .map_or(pled_harness_types::ModelTier::Standard, |route| {
                            crate::views::route_tier(&app.core.models, route)
                        });
                    if let Some(pane) = &this.settings_pane {
                        pane.update(cx, |pane, cx| pane.open_profile_editor(tier, cx));
                    }
                }
                ModelPickerEvent::ViewChanged(view) => {
                    this.app.update(cx, |app, _| app.set_picker_view(*view));
                }
                ModelPickerEvent::Close => this.close_overlay(window, cx),
            },
        );
        self.set_overlay(ActiveOverlay::ModelPicker(picker), Some(sub), prior, cx);
    }

    pub(super) fn open_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prior = self.capture_pre_overlay_focus(window, cx);
        self.app.update(cx, |app, cx| app.list_sessions(cx));
        let mut entries = build_session_entries(self.app.read(cx));
        apply_session_spoilers(&mut entries, &self.session_spoilers);
        let switcher = cx.new(|cx| SessionSwitcher::new(entries, window, cx));
        let sub = cx.subscribe_in(
            &switcher,
            window,
            |this, _, ev: &SessionSwitcherEvent, window, cx| match ev {
                SessionSwitcherEvent::Switch(id) => {
                    this.close_overlay(window, cx);
                    if this.active_view != ActiveView::Chat {
                        this.close_full_view(window, cx);
                    }
                    this.app
                        .update(cx, |app, cx| app.switch_session(id.clone(), cx));
                }
                SessionSwitcherEvent::NewSession => this.trigger_new_session(window, cx),
                SessionSwitcherEvent::Rename { id, name } => {
                    this.app.update(cx, |app, cx| {
                        app.rename_session(id.clone(), name.clone(), cx);
                    });
                }
                SessionSwitcherEvent::Delete(id) => {
                    if this.session_spoilers.prune(std::slice::from_ref(id)) {
                        this.app
                            .read(cx)
                            .persist_session_spoilers(this.session_spoilers.clone());
                    }
                    this.composer.update(cx, |composer, _| {
                        composer.remove_session_draft(id);
                    });
                    this.app
                        .update(cx, |app, cx| app.delete_session(id.clone(), cx));
                }
                SessionSwitcherEvent::Closed => this.close_overlay(window, cx),
            },
        );
        self.set_overlay(ActiveOverlay::Sessions(switcher), Some(sub), prior, cx);
    }

    pub(super) fn open_paste_editor(
        &mut self,
        chip_id: u64,
        filename: String,
        initial_text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prior = self.capture_pre_overlay_focus(window, cx);
        let editor =
            cx.new(|cx| PasteEditorOverlay::new(chip_id, filename, initial_text, window, cx));
        let sub = cx.subscribe_in(
            &editor,
            window,
            |this, _, ev: &PasteEditorEvent, window, cx| match ev {
                PasteEditorEvent::Saved { chip_id, text } => {
                    let (chip_id, text) = (*chip_id, text.clone());
                    this.close_overlay(window, cx);
                    this.composer.update(cx, |composer, cx| {
                        composer.update_pasted_text(chip_id, text, cx);
                    });
                }
                PasteEditorEvent::Unwrapped { chip_id } => {
                    let chip_id = *chip_id;
                    this.close_overlay(window, cx);
                    this.composer.update(cx, |composer, cx| {
                        composer.unwrap_pasted_text(chip_id, cx);
                    });
                }
                PasteEditorEvent::Removed { chip_id } => {
                    let chip_id = *chip_id;
                    this.close_overlay(window, cx);
                    this.composer.update(cx, |composer, cx| {
                        composer.remove_attachment_by_id(chip_id, cx);
                    });
                }
                PasteEditorEvent::Closed => {
                    this.close_overlay(window, cx);
                    this.composer
                        .update(cx, |composer, cx| composer.close_paste_editor(cx));
                }
            },
        );
        self.set_overlay(ActiveOverlay::PasteEditor(editor), Some(sub), prior, cx);
    }

    pub(super) fn open_prompt_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.overlay, Some(ActiveOverlay::PromptHistory(_))) {
            self.close_overlay(window, cx);
            return;
        }
        let (history_file, cwd) = {
            let app = self.app.read(cx);
            (app.core.paths.history_file(), app.core.cwd())
        };
        let weak = cx.weak_entity();
        cx.spawn_in(window, async move |_, cx| {
            let oldest_first: Vec<String> = cx
                .background_spawn(async move {
                    let mut entries = pled_harness_app::state::history_store::load_entries(
                        &history_file,
                        &cwd,
                        MAX_PROMPT_HISTORY_ENTRIES,
                    );
                    entries.reverse();
                    entries.into_iter().map(|entry| entry.text).collect()
                })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| {
                let prior = this.capture_pre_overlay_focus(window, cx);
                let modal =
                    cx.new(|cx| PromptHistoryOverlay::from_oldest_first(oldest_first, window, cx));
                let sub = cx.subscribe_in(
                    &modal,
                    window,
                    |this, _, ev: &PromptHistoryEvent, window, cx| match ev {
                        PromptHistoryEvent::Selected(text) => {
                            let text = text.clone();
                            this.close_overlay(window, cx);
                            this.composer
                                .update(cx, |composer, cx| composer.insert_text(&text, cx));
                            this.focus_composer(window, cx);
                        }
                        PromptHistoryEvent::Closed => {
                            this.close_overlay(window, cx);
                        }
                    },
                );
                this.set_overlay(ActiveOverlay::PromptHistory(modal), Some(sub), prior, cx);
            });
        })
        .detach();
    }

    pub(super) fn open_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prior = self.capture_pre_overlay_focus(window, cx);
        let sheet = cx.new(|cx| ShortcutsSheet::new(super::keymap::shortcuts(cx), window, cx));
        let sub = cx.subscribe_in(
            &sheet,
            window,
            |this, _, ev: &ShortcutsSheetEvent, window, cx| match ev {
                ShortcutsSheetEvent::Closed => this.close_overlay(window, cx),
            },
        );
        self.set_overlay(ActiveOverlay::Shortcuts(sheet), Some(sub), prior, cx);
    }

    pub(super) fn open_agent_peek(
        &mut self,
        agent: AgentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prior = self.capture_pre_overlay_focus(window, cx);
        self.app
            .update(cx, |app, cx| app.open_agent_peek(agent.clone(), cx));
        let Some(data) = build_agent_peek_data(self.app.read(cx), &agent) else {
            return;
        };
        let anchor = self
            .peek_anchors
            .borrow()
            .get(&agent)
            .copied()
            .unwrap_or_else(|| {
                let frame = crate::frame::bounds(window, cx);
                Bounds::new(
                    point(
                        frame.origin.x + frame.size.width - px(360.0),
                        frame.origin.y + px(120.0),
                    ),
                    size(px(24.0), px(24.0)),
                )
            });
        let peek = cx.new(|cx| AgentPeek::new(anchor, data, window, cx));
        let sub = cx.subscribe_in(
            &peek,
            window,
            |this, _, ev: &AgentPeekEvent, window, cx| match ev {
                AgentPeekEvent::Open(id) => {
                    this.close_overlay(window, cx);
                    this.open_rail_detail(RailDetail::Agent(id.clone()), window, cx);
                }
                AgentPeekEvent::Stop(id) => {
                    this.app
                        .update(cx, |app, cx| app.stop_agent(id.clone(), cx));
                }
                AgentPeekEvent::Steer { id, message } => {
                    this.app.update(cx, |app, cx| {
                        app.steer_agent(id.clone(), message.clone(), cx);
                    });
                }
                AgentPeekEvent::Closed => this.close_overlay(window, cx),
            },
        );
        self.set_overlay(
            ActiveOverlay::AgentPeek {
                agent,
                entity: peek,
            },
            Some(sub),
            prior,
            cx,
        );
    }

    pub(super) fn capture_pre_overlay_focus(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<FocusHandle> {
        if self.overlay.is_none() {
            window.focused(cx)
        } else {
            None
        }
    }

    pub(super) fn set_overlay(
        &mut self,
        overlay: ActiveOverlay,
        sub: Option<Subscription>,
        captured_focus: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        let replacing = self.overlay.is_some();
        self.focus_stack.push_open(replacing, captured_focus);
        if matches!(self.overlay, Some(ActiveOverlay::AgentPeek { .. }))
            && !matches!(overlay, ActiveOverlay::AgentPeek { .. })
        {
            self.app.update(cx, |app, cx| app.close_agent_peek(cx));
        }
        self.overlay = Some(overlay);
        self.overlay_sub = sub;
        cx.notify();
    }

    pub(super) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_peek = matches!(self.overlay, Some(ActiveOverlay::AgentPeek { .. }));
        let was_paste_editor = matches!(self.overlay, Some(ActiveOverlay::PasteEditor(_)));
        self.overlay = None;
        self.overlay_sub = None;
        self.reset_confirm_armed = false;
        if was_peek {
            self.app.update(cx, |app, cx| app.close_agent_peek(cx));
        }
        if was_paste_editor {
            self.composer
                .update(cx, |composer, cx| composer.close_paste_editor(cx));
        }
        if let Some(saved_focus) = self.focus_stack.pop_close() {
            match saved_focus {
                Some(handle) => window.focus(&handle, cx),
                None if self.active_view == ActiveView::Chat && self.first_run.is_none() => {
                    self.focus_composer(window, cx);
                }
                None => window.focus(&self.focus_handle, cx),
            }
        }
        cx.notify();
    }

    pub(super) fn open_eviction_dialog(
        &mut self,
        notice: EvictionNotice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.eviction_prior_focus = window.focused(cx);
        let take_focus = self.may_move_focus(window, cx);
        let dialog = cx.new(|cx| EvictionDialog::new(notice, take_focus, window, cx));
        let sub = cx.subscribe_in(
            &dialog,
            window,
            |this, _, ev: &EvictionDialogEvent, window, cx| match ev {
                EvictionDialogEvent::Dismiss {
                    dont_show_again,
                    open_settings,
                } => this.close_eviction_dialog(*dont_show_again, *open_settings, window, cx),
            },
        );
        self.eviction_dialog = Some(dialog);
        self.eviction_sub = Some(sub);
        cx.notify();
    }

    pub(super) fn close_eviction_dialog(
        &mut self,
        dont_show_again: bool,
        open_settings: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.eviction_dialog = None;
        self.eviction_sub = None;
        let prior = self.eviction_prior_focus.take();
        self.app
            .update(cx, |app, _| app.dismiss_eviction_notice(dont_show_again));
        if open_settings {
            self.open_settings(SettingsTab::Providers, window, cx);
            return;
        }
        if let Some(handle) = prior {
            window.focus(&handle, cx);
        } else if self.active_view == ActiveView::Chat && self.first_run.is_none() {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }
}
