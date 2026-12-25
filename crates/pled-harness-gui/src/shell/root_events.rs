//! Full-view management, rail detail navigation, and child-entity event dispatchers for [`Shell`].

use std::time::Instant;

use gpui::prelude::*;
use gpui::{ClipboardItem, Context, Focusable, ModifiersChangedEvent, Window};
use pled_harness_app::commands::{MenuTarget, UiCommand};
use pled_harness_app::state::PanelTarget;
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;
use pled_harness_types::{AgentId, ModelRoute, SessionId};

use crate::composer::ComposerEvent;
use crate::embed::SettingsRequest;
use crate::overlays::context_menu::{
    SelectionAction, SelectionContext, SelectionMenu, SelectionMenuEvent,
};
use crate::overlays::models::ModelUseFor;
use crate::theme::{ActiveTheme as _, ThemeMode};
use crate::transcript::TranscriptViewEvent;
use crate::views::{ContextView, ContextViewEvent, EmptySessionEvent, EmptyShortcutAction};

use super::layout::{ActiveView, RailDetail};
use super::overlays::{ActiveOverlay, build_context_snapshot};
use super::rail_detail::TaskLogFilter;
use super::root::Shell;
use super::settings_pane::{SettingsPane, SettingsPaneEvent};

impl Shell {
    /// Shows the settings on `tab`: a page of this shell when standalone; when embedded the host
    /// decides (by default Pled Harness's own settings window opens).
    pub(crate) fn open_settings(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_overlay(window, cx);
        self.drawer = None;
        if let Some(host) = self.hosting.host().cloned() {
            host.open_settings(SettingsRequest::new(self.app.clone(), tab), window, cx);
            cx.notify();
            return;
        }
        let app = self.app.clone();
        let pane = cx.new(|cx| SettingsPane::new(app, tab, window, cx));
        let sub = cx.subscribe_in(
            &pane,
            window,
            |this, _, event: &SettingsPaneEvent, window, cx| match event {
                SettingsPaneEvent::Close => this.close_full_view(window, cx),
                SettingsPaneEvent::ImportSetupFile => {
                    this.prompt_import_setup_file(window, cx);
                }
            },
        );
        self.settings_pane = Some(pane);
        self.context_view = None;
        self.view_sub = Some(sub);
        self.active_view = ActiveView::Settings;
        cx.notify();
    }

    pub(super) fn open_context_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_rate_limits_if_stale(cx);
        self.close_overlay(window, cx);
        self.drawer = None;
        self.context_kept.clear();
        self.app
            .update(cx, |app, cx| app.request_context_breakdown(cx));
        let snap = build_context_snapshot(self.app.read(cx), &self.context_kept);
        let view = cx.new(|cx| ContextView::new(snap, window, cx));
        let sub = cx.subscribe_in(
            &view,
            window,
            |this, view, ev: &ContextViewEvent, window, cx| match ev {
                ContextViewEvent::Close => this.close_full_view(window, cx),
                ContextViewEvent::CompactNow => {
                    this.app.update(cx, |app, cx| app.compact_now(cx));
                }
                ContextViewEvent::PruneNow { .. } => {
                    // The daemon recomputes what is flagged; only the kept ids travel.
                    let keep: Vec<String> = this.context_kept.iter().cloned().collect();
                    this.app.update(cx, |app, cx| app.prune_context(keep, cx));
                }
                ContextViewEvent::SetChunkKeep { id, keep } => {
                    if *keep {
                        this.context_kept.insert(id.0.to_string());
                    } else {
                        this.context_kept.remove(&*id.0);
                    }
                }
                ContextViewEvent::KeepAll => {
                    let flagged: Vec<String> = view
                        .read(cx)
                        .snapshot()
                        .chunks
                        .iter()
                        .filter(|chunk| chunk.has_prune_mark())
                        .map(|chunk| chunk.id.0.to_string())
                        .collect();
                    this.context_kept.extend(flagged);
                }
                ContextViewEvent::AllowAllPruning => this.context_kept.clear(),
            },
        );
        window.focus(&view.focus_handle(cx), cx);
        self.context_view = Some(view);
        self.settings_pane = None;
        self.view_sub = Some(sub);
        self.active_view = ActiveView::Context;
        cx.notify();
    }

    pub(super) fn close_full_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_view = ActiveView::Chat;
        self.context_view = None;
        self.context_kept.clear();
        self.settings_pane = None;
        self.view_sub = None;
        self.focus_composer(window, cx);
        cx.notify();
    }

    pub(super) fn open_rail_detail(&mut self, detail: RailDetail, cx: &mut Context<Self>) {
        // The panel target is what the daemon-side panel loads; the output viewer has its own
        // reads and no panel, so opening it lets go of the one a previous detail held.
        let target = match &detail {
            RailDetail::Agent(id) => Some(PanelTarget::Agent(id.clone())),
            RailDetail::Task(id) => Some(PanelTarget::Task(id.clone())),
            RailDetail::FileDiff(path) => Some(PanelTarget::FileDiff { path: path.clone() }),
            RailDetail::ToolOutput(_) | RailDetail::File(_) => None,
        };
        let output_call = match &detail {
            RailDetail::ToolOutput(call_id) => Some(call_id.clone()),
            RailDetail::Agent(_)
            | RailDetail::Task(_)
            | RailDetail::FileDiff(_)
            | RailDetail::File(_) => None,
        };
        let file = match &detail {
            RailDetail::File(path) => Some(path.clone()),
            RailDetail::Agent(_)
            | RailDetail::Task(_)
            | RailDetail::FileDiff(_)
            | RailDetail::ToolOutput(_) => None,
        };
        self.rail_detail = Some(detail);
        self.task_filter = TaskLogFilter::All;
        self.app.update(cx, |app, cx| {
            match target {
                Some(target) => app.open_panel(target, cx),
                None => app.close_panel(cx),
            }
            match output_call {
                // Only the main agent's rows can ask: the transcript pane draws no other.
                Some(call_id) => app.open_tool_output(AgentId::main(), call_id, cx),
                None => app.close_tool_output(cx),
            }
            match file {
                Some(path) => app.open_file_viewer(path, cx),
                None => app.close_file_viewer(cx),
            }
        });
        cx.notify();
    }

    pub(super) fn close_rail_detail(&mut self, cx: &mut Context<Self>) {
        self.rail_detail = None;
        self.app.update(cx, |app, cx| {
            app.close_panel(cx);
            app.close_tool_output(cx);
            app.close_file_viewer(cx);
        });
        cx.notify();
    }

    pub(super) fn on_transcript_event(
        &mut self,
        event: &TranscriptViewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TranscriptViewEvent::SelectionContextMenu(menu_ev) => {
                let prior = self.capture_pre_overlay_focus(window, cx);
                let menu = cx.new(|cx| SelectionMenu::from_markdown_event(menu_ev, window, cx));
                let sub = cx.subscribe_in(
                    &menu,
                    window,
                    |this, entity, ev: &SelectionMenuEvent, window, cx| match ev {
                        SelectionMenuEvent::Selected(action) => {
                            let selection_ctx = entity.read(cx).context().clone();
                            this.close_overlay(window, cx);
                            this.handle_selection_action(*action, &selection_ctx, window, cx);
                        }
                        SelectionMenuEvent::Closed => this.close_overlay(window, cx),
                    },
                );
                self.set_overlay(ActiveOverlay::Selection(menu), Some(sub), prior, cx);
            }
            TranscriptViewEvent::LinkClicked(url) => self.open_link(url, window, cx),
            TranscriptViewEvent::OpenFile(path) => self.open_abs_file(path, window, cx),
            TranscriptViewEvent::PermissionDecision {
                id,
                decision,
                reason,
            } => {
                self.app.update(cx, |app, cx| {
                    app.reply_permission(id.clone(), *decision, reason.clone(), cx);
                });
            }
            TranscriptViewEvent::ExplainPermission(id) => {
                self.app
                    .update(cx, |app, cx| app.explain_permission(id.clone(), cx));
            }
            TranscriptViewEvent::AnswerQuestion { id, answer } => {
                self.app.update(cx, |app, cx| {
                    app.answer_question(id.clone(), answer.clone(), cx);
                });
            }
            TranscriptViewEvent::ShowToolDetails(call_id) => {
                self.app.update(cx, |app, cx| {
                    app.request_tool_details(AgentId::main(), call_id.clone(), cx);
                });
            }
            TranscriptViewEvent::ShowToolOutput(call_id) => {
                self.rail_pref = true;
                self.open_rail_detail(RailDetail::ToolOutput(call_id.clone()), cx);
            }
            TranscriptViewEvent::ShowTaskTail(task_id) => {
                self.app
                    .update(cx, |app, _| app.retry_task_tail(task_id.clone()));
            }
            TranscriptViewEvent::EnsureTaskTail(task_id) => {
                self.app
                    .update(cx, |app, _| app.request_task_tail(task_id.clone()));
            }
            TranscriptViewEvent::OpenTask(task_id) => {
                self.rail_pref = true;
                self.open_rail_detail(RailDetail::Task(task_id.clone()), cx);
            }
            TranscriptViewEvent::LoadOlderHistory => {
                self.app.update(cx, |app, cx| app.load_older_history(cx));
            }
            TranscriptViewEvent::OpenModelPicker => {
                self.open_model_picker(None, window, cx);
            }
            TranscriptViewEvent::BranchFrom {
                item_seq,
                exclusive,
                prefill,
            } => {
                let item_seq = *item_seq;
                let exclusive = *exclusive;
                let prefill = prefill.clone();
                self.app.update(cx, |app, cx| {
                    if let Some(session) = app.core.session.meta.as_ref().map(|m| m.id.clone()) {
                        app.clone_session(session, Some(item_seq), exclusive, None, prefill, cx);
                    }
                });
            }
            TranscriptViewEvent::FindClosed | TranscriptViewEvent::LightboxClosed => {
                self.focus_composer(window, cx);
            }
        }
    }

    pub(super) fn on_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::Submit {
                text,
                images,
                files,
                steer,
            } => {
                self.double_esc.reset();
                self.composer.update(cx, |c, cx| c.set_esc_armed(false, cx));
                self.app.update(cx, |app, cx| {
                    app.submit_prompt_with_files(
                        text.clone(),
                        images.clone(),
                        files.clone(),
                        *steer,
                        cx,
                    );
                });
            }
            ComposerEvent::SendNow {
                text,
                images,
                files,
            } => {
                self.double_esc.reset();
                self.composer.update(cx, |c, cx| c.set_esc_armed(false, cx));
                self.app.update(cx, |app, cx| {
                    app.send_prompt_now_with_files(text.clone(), images.clone(), files.clone(), cx);
                });
            }
            ComposerEvent::SendQueuedNow => {
                self.app
                    .update(cx, |app, cx| app.send_queued_prompt_now(cx));
                self.sync_composer_chrome(cx);
            }
            ComposerEvent::InterruptAndRunNow => {
                self.app.update(cx, |app, cx| app.interrupt(cx));
            }
            ComposerEvent::SetupFileDropped(path) => {
                self.import_setup_from_path(path.clone(), false, window, cx);
            }
            ComposerEvent::AttachRejected(rejection) => {
                self.toast_error(&t!("shell-attach-failed"), Some(rejection.message()), cx);
            }
            ComposerEvent::Stop => {
                self.app.update(cx, |app, cx| app.interrupt(cx));
            }
            ComposerEvent::RecallQueued => {
                // Queued prompts wait client-side until the turn ends, so the
                // newest one can be taken back before it reaches the daemon.
                let prompt = self
                    .app
                    .update(cx, |app, _| app.core.session.input.queue_pop_back());
                if let Some(prompt) = prompt {
                    self.composer.update(cx, |c, cx| {
                        c.restore_queued_message(&prompt.text, prompt.images, prompt.files, cx)
                    });
                }
                self.sync_composer_chrome(cx);
            }
            ComposerEvent::ModeCycle => {
                self.app.update(cx, |app, cx| app.cycle_mode(cx));
            }
            ComposerEvent::ModeWheel(step) => {
                self.app.update(cx, |app, cx| app.step_mode(*step, cx));
            }
            ComposerEvent::EffortWheel(step) => {
                self.app.update(cx, |app, cx| app.step_effort(*step, cx));
            }
            ComposerEvent::OpenModelPicker => {
                self.open_model_picker(None, window, cx);
            }
            ComposerEvent::MentionPopup { open } => {
                self.app.update(cx, |app, _| {
                    if *open {
                        app.ensure_file_index();
                    } else {
                        app.release_file_index();
                    }
                });
            }
            ComposerEvent::OpenEffortMenu => {
                let prior = self.capture_pre_overlay_focus(window, cx);
                let anchor = self.composer.read(cx).effort_anchor_bounds(window, cx);
                self.set_overlay(ActiveOverlay::EffortPopover { anchor }, None, prior, cx);
            }
            ComposerEvent::VoiceToggle => {
                self.toggle_voice_input(crate::voice::VoiceTrigger::Button, cx);
            }
            ComposerEvent::VoiceFinish => {
                self.voice_key_down_at = None;
                self.app.update(cx, |app, cx| app.finish_voice(cx));
            }
            ComposerEvent::VoiceCancel => {
                self.voice_key_down_at = None;
                self.app.update(cx, |app, cx| app.cancel_voice(cx));
            }
        }
    }

    pub(super) fn on_empty_session_event(
        &mut self,
        event: &EmptySessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EmptySessionEvent::OpenContextFile(path) => {
                self.composer.update(cx, |c, cx| {
                    c.insert_text(&format!("@{path}"), cx);
                });
                self.focus_composer(window, cx);
            }
            EmptySessionEvent::OpenSession(id) => {
                self.app
                    .update(cx, |app, cx| app.switch_session(id.clone(), cx));
            }
            EmptySessionEvent::BrowseSessions => self.open_sessions(window, cx),
            EmptySessionEvent::TriggerShortcut(shortcut) => match shortcut {
                EmptyShortcutAction::CommandPalette => self.open_palette("", window, cx),
                EmptyShortcutAction::Shortcuts => self.open_shortcuts(window, cx),
                EmptyShortcutAction::ModelPicker => self.open_model_picker(None, window, cx),
                EmptyShortcutAction::CycleEffort => {
                    self.app.update(cx, |app, cx| app.cycle_effort(cx));
                }
                EmptyShortcutAction::CycleMode => {
                    self.app.update(cx, |app, cx| app.cycle_mode(cx));
                }
                EmptyShortcutAction::Sessions => self.open_sessions(window, cx),
                EmptyShortcutAction::SlashCommands => {
                    self.composer.update(cx, |c, cx| c.set_text("/", cx));
                    self.focus_composer(window, cx);
                }
                EmptyShortcutAction::MentionFiles => {
                    self.app.update(cx, |app, _| app.ensure_file_index());
                    self.composer.update(cx, |c, cx| c.set_text("@", cx));
                    self.focus_composer(window, cx);
                }
            },
        }
    }

    pub(super) fn handle_ui_command(
        &mut self,
        cmd: &UiCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            UiCommand::LoginPicker => self.open_model_picker(None, window, cx),
            UiCommand::ModelPicker { query } => self.open_model_picker(query.clone(), window, cx),
            UiCommand::EffortPicker { .. } => {
                let prior = self.capture_pre_overlay_focus(window, cx);
                let anchor = self.composer.read(cx).effort_anchor_bounds(window, cx);
                self.set_overlay(ActiveOverlay::EffortPopover { anchor }, None, prior, cx);
            }
            UiCommand::ModePicker { .. } => {
                self.app.update(cx, |app, cx| app.cycle_mode(cx));
            }
            UiCommand::ThemePicker => self.open_settings(SettingsTab::Appearance, window, cx),
            UiCommand::SetTheme(name) => {
                self.app.update(cx, |app, cx| {
                    app.update_setting(
                        "gui.theme",
                        pled_harness_config::toml::Value::String(name.clone()),
                        cx,
                    );
                });
            }
            UiCommand::EnableInstructions { files, foreign } => {
                self.app
                    .update(cx, |app, cx| app.enable_instructions(files, *foreign, cx));
            }
            UiCommand::OpenMenu(target) => match target {
                MenuTarget::Root => self.open_palette("", window, cx),
                MenuTarget::Sessions => self.open_sessions(window, cx),
                MenuTarget::Mcp => self.open_settings(SettingsTab::Tools, window, cx),
                MenuTarget::Plugins { .. } => self.open_settings(SettingsTab::Plugins, window, cx),
                MenuTarget::Keys | MenuTarget::Help => self.open_shortcuts(window, cx),
                MenuTarget::Import => self.open_settings(SettingsTab::Providers, window, cx),
            },
            UiCommand::OpenSettings => self.open_settings(SettingsTab::Appearance, window, cx),
            UiCommand::OpenRemote => self.open_settings(SettingsTab::Remote, window, cx),
            UiCommand::OpenBugReport { initial_text } => {
                self.open_bug_report_dialog(initial_text.clone(), window, cx);
            }
            UiCommand::OpenFeedback { initial_text } => {
                self.open_feedback_dialog(initial_text.clone(), window, cx);
            }
            UiCommand::Quit => cx.quit(),
            UiCommand::SessionLeft => {
                self.rail_detail = None;
                cx.notify();
            }
        }
    }

    pub(super) fn handle_palette_item(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action_id) = id.strip_prefix("action:") {
            match action_id {
                "new_session" => self.trigger_new_session(window, cx),
                "clone_session" => {
                    self.app.update(cx, |app, cx| {
                        if let Some(session) = app.core.session.meta.as_ref().map(|m| m.id.clone())
                        {
                            app.clone_session(session, None, false, None, None, cx);
                        }
                    });
                }
                "branch_latest" => {
                    self.app.update(cx, |app, cx| app.branch_from_latest(cx));
                }
                "sessions" => self.open_sessions(window, cx),
                "model_picker" => self.open_model_picker(None, window, cx),
                "cycle_mode" => self.app.update(cx, |app, cx| app.cycle_mode(cx)),
                "cycle_effort" => self.app.update(cx, |app, cx| app.cycle_effort(cx)),
                "voice" => {
                    self.focus_composer(window, cx);
                    self.toggle_voice_input(crate::voice::VoiceTrigger::Button, cx);
                }
                "context" => self.open_context_view(window, cx),
                "compact" => self.app.update(cx, |app, cx| app.compact_now(cx)),
                "clear" => self.app.update(cx, |app, cx| app.clear_context(cx)),
                "settings" => self.open_settings(SettingsTab::Appearance, window, cx),
                "toggle_beginner_mode" => {
                    let next = !self.app.read(cx).is_beginner_mode();
                    self.app.update(cx, |app, cx| {
                        app.update_setting(
                            "ui.beginner_mode",
                            pled_harness_config::toml::Value::Boolean(next),
                            cx,
                        );
                    });
                }
                super::root_remote::CONNECT_REMOTE => self.open_connect_remote(cx),
                "report_bug" => self.open_bug_report_dialog(None, window, cx),
                "send_feedback" => self.open_feedback_dialog(None, window, cx),
                "shortcuts" => self.open_shortcuts(window, cx),
                "toggle_sidebar" => self.toggle_sidebar_inner(window, cx),
                "toggle_rail" => self.toggle_rail_inner(cx),
                "switch_theme" => {
                    let next_name = match cx.theme().mode {
                        ThemeMode::Dark => "graphite",
                        ThemeMode::Light => "pled-light",
                    };
                    self.app.update(cx, |app, cx| {
                        app.update_setting(
                            "gui.theme",
                            pled_harness_config::toml::Value::String(next_name.to_owned()),
                            cx,
                        );
                    });
                }
                "stop" => self.app.update(cx, |app, cx| app.interrupt(cx)),
                _ => {}
            }
            return;
        }
        if id.starts_with('/') {
            self.app.update(cx, |app, cx| {
                app.submit_prompt(id.to_owned(), Vec::new(), false, cx);
            });
            return;
        }
        if let Some(route_raw) = id.strip_prefix("model:")
            && let Some((provider, model)) = route_raw.split_once('/')
        {
            let route = ModelRoute::new(provider, model);
            self.app.update(cx, |app, cx| {
                app.apply_model_selection(route, None, ModelUseFor::Session, cx);
            });
            return;
        }
        if let Some(sess_id) = id.strip_prefix("session:") {
            if self.active_view != ActiveView::Chat {
                self.close_full_view(window, cx);
            }
            self.app.update(cx, |app, cx| {
                app.switch_session(SessionId::new(sess_id), cx)
            });
            return;
        }
        if let Some(tab_label) = id.strip_prefix("settings_tab:") {
            let tab = SettingsTab::ALL
                .into_iter()
                .find(|t| t.label() == tab_label)
                .unwrap_or(SettingsTab::Appearance);
            self.open_settings(tab, window, cx);
            return;
        }
        if let Some(file_path) = id.strip_prefix("file:") {
            self.composer.update(cx, |c, cx| {
                c.insert_text(&format!("@{file_path}"), cx);
            });
            self.focus_composer(window, cx);
        }
    }

    fn handle_selection_action(
        &mut self,
        action: SelectionAction,
        selection: &SelectionContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SelectionAction::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(selection.text.clone()));
            }
            SelectionAction::CopyMarkdown => {
                let md = if selection.markdown.is_empty() {
                    selection.text.clone()
                } else {
                    selection.markdown.clone()
                };
                cx.write_to_clipboard(ClipboardItem::new_string(md));
            }
            SelectionAction::Quote => {
                let quoted = selection.format_quote();
                self.composer.update(cx, |c, cx| c.insert_text(&quoted, cx));
                self.focus_composer(window, cx);
            }
            SelectionAction::Ask => {
                let seed = selection.format_ask_prompt();
                self.composer.update(cx, |c, cx| c.set_text(seed, cx));
                self.focus_composer(window, cx);
            }
            SelectionAction::Explain => {
                let prompt = selection.format_explain_prompt();
                self.app.update(cx, |app, cx| {
                    app.submit_prompt(prompt, Vec::new(), false, cx)
                });
            }
            SelectionAction::SearchProject => {
                let query = selection.search_query();
                self.open_palette(&query, window, cx);
            }
        }
    }

    pub(super) fn on_modifiers_changed(
        &mut self,
        ev: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !ev.modifiers.alt && self.voice_key_down_at.is_some() {
            self.release_voice_hotkey(cx);
        }
        let (enabled, threshold_ms) = {
            let keys = &self.app.read(cx).core.config.keys;
            (
                keys.double_shift_enabled(),
                keys.double_shift_threshold_ms(),
            )
        };
        if !enabled {
            return;
        }
        if self
            .double_shift
            .on_modifiers_changed(ev.modifiers, Instant::now(), threshold_ms)
        {
            if self.overlay.is_none() {
                self.open_palette("", window, cx);
            } else if matches!(self.overlay, Some(ActiveOverlay::Palette(_))) {
                self.close_overlay(window, cx);
            }
        }
    }
}
