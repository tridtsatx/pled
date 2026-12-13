//! The settings page together with everything it reports: the page is shown inside the
//! [`Shell`](super::Shell) (standalone) or in a window of its own (an embedded panel opens
//! Pled Harness's settings in a separate window, see `embed::settings_window`). Both hosts share this
//! one entity, so a setting means the same wherever it is changed.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{App, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window};
use pled_harness_app::action::Action;
use pled_harness_config::registry::SettingsTab;
use pled_harness_config::toml;
use pled_harness_i18n::t;
use pled_harness_types::{MemoryOp, Request, ToastLevel};

use crate::app::{AppModel, AppUpdate};
use crate::views::provider_proxy::proxy_reset_key;
use crate::views::{SettingsAction, SettingsEvent, SettingsView, ThemeAction};

use super::overlays::build_settings_input;

/// What the pane asks of whoever shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsPaneEvent {
    /// Leave the settings page (Esc, the close button, a slash command picked from it).
    Close,
}

/// The settings page and its wiring to the [`AppModel`].
pub struct SettingsPane {
    app: Entity<AppModel>,
    view: Entity<SettingsView>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SettingsPaneEvent> for SettingsPane {}

impl Focusable for SettingsPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.view.focus_handle(cx)
    }
}

impl SettingsPane {
    /// Opens the page on `tab`, asking the daemon for what that page shows.
    pub fn new(
        app: Entity<AppModel>,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        app.update(cx, |app, cx| {
            app.request_runtime_stats();
            if tab == SettingsTab::Providers || app.core.auth_providers.is_empty() {
                app.list_auth(cx);
                app.list_models(cx);
            }
            if tab == SettingsTab::Sandbox && app.core.sandbox_status.is_none() {
                app.dispatch_ui_action(Action::Send(Request::SandboxStatus), cx);
            }
            if tab == SettingsTab::Network && app.core.network_status.is_none() {
                app.dispatch_ui_action(Action::Send(Request::NetworkStatus), cx);
            }
            if tab == SettingsTab::Remote && app.core.remote_status.is_none() {
                app.dispatch_ui_action(Action::Send(Request::RemoteStatus), cx);
            }
            if tab == SettingsTab::Privacy && app.core.telemetry_status.is_none() {
                app.dispatch_ui_action(Action::Send(Request::TelemetryStatus), cx);
            }
            if tab == SettingsTab::Disk {
                app.dispatch_ui_action(Action::Send(Request::DiskUsage), cx);
            }
            if tab == SettingsTab::Updates && app.core.update_status.is_none() {
                app.dispatch_ui_action(Action::Send(Request::UpdateStatus), cx);
            }
        });
        let input = settings_input(&app, tab, cx);
        let view = cx.new(|cx| SettingsView::new(input, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &view,
                window,
                |this, _, event: &SettingsEvent, window, cx| {
                    this.on_settings_event(event, window, cx);
                },
            ),
            cx.subscribe_in(&app, window, |this, _, update: &AppUpdate, window, cx| {
                this.on_app_update(update, window, cx);
            }),
            // The themes directory is watched only while the theme page is showing.
            cx.on_release(|this, cx| {
                this.app
                    .update(cx, |app, cx| app.set_theme_picker_open(false, cx));
            }),
        ];
        let pane = Self {
            app,
            view,
            _subscriptions: subscriptions,
        };
        pane.sync_theme_page(cx);
        if tab == SettingsTab::Context {
            pane.view
                .update(cx, |view, cx| view.request_memory_status_once(cx));
        }
        pane
    }

    /// Opens the profile editor of `tier` on the Model page.
    pub fn open_profile_editor(
        &mut self,
        tier: pled_harness_types::ModelTier,
        cx: &mut Context<Self>,
    ) {
        self.view
            .update(cx, |view, cx| view.open_profile_editor(tier, cx));
    }

    /// Shows `tab` (the page is already open).
    pub fn select_tab(&mut self, tab: SettingsTab, window: &Window, cx: &mut Context<Self>) {
        self.view
            .update(cx, |view, cx| view.select_tab(tab, window, cx));
        self.sync_theme_page(cx);
    }

    /// Tells the app whether the theme page is showing.
    fn sync_theme_page(&self, cx: &mut Context<Self>) {
        let open = self.view.read(cx).active_tab() == SettingsTab::Appearance;
        self.app
            .update(cx, |app, cx| app.set_theme_picker_open(open, cx));
    }

    /// Sends a remote-control request on the daemon connection.
    fn send_remote(&self, request: Request, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| {
            app.dispatch_ui_action(Action::Send(request), cx);
        });
    }

    /// Sends an update request on the daemon connection.
    fn send_update(&self, request: Request, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| {
            app.dispatch_ui_action(Action::Send(request), cx);
        });
    }

    /// Re-reads what the page shows when the app's state behind it moved.
    fn on_app_update(&mut self, update: &AppUpdate, window: &mut Window, cx: &mut Context<Self>) {
        if update.themes && self.view.read(cx).active_tab() == SettingsTab::Appearance {
            self.view.update(cx, |view, cx| view.refresh_themes(cx));
        }
        let project_changed = self.view.read(cx).memory_project() != self.app.read(cx).core.cwd();
        if update.settings
            || update.auth
            || update.models
            || update.sessions
            || update.session_reset
            || project_changed
        {
            let input = settings_input(&self.app, SettingsTab::Appearance, cx);
            self.view.update(cx, |view, cx| {
                view.set_input(input, window, cx);
                if view.active_tab() == SettingsTab::Context {
                    view.request_memory_status_once(cx);
                }
            });
        }
        for outcome in &update.auth_save_outcomes {
            self.view.update(cx, |view, cx| {
                view.apply_auth_save_outcome(outcome, window, cx)
            });
        }
    }

    fn on_settings_event(
        &mut self,
        event: &SettingsEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SettingsEvent::Changed { key, value } => {
                // The daemon applies the switch itself (id, counters) and answers with the
                // new status; the same write below keeps this window's config in step.
                if *key == "telemetry.enabled"
                    && let Some(enabled) = value.as_bool()
                {
                    self.send_update(Request::TelemetrySetEnabled { enabled }, cx);
                }
                self.app.update(cx, |app, cx| {
                    app.update_setting(*key, value.clone(), cx);
                });
            }
            SettingsEvent::Reset { key } => {
                if *key == "telemetry.enabled" {
                    self.send_update(Request::TelemetrySetEnabled { enabled: false }, cx);
                }
                self.app.update(cx, |app, cx| app.reset_setting(*key, cx));
            }
            SettingsEvent::Action(action) => self.on_action(action, cx),
        }
    }

    fn on_action(&mut self, action: &SettingsAction, cx: &mut Context<Self>) {
        match action {
            SettingsAction::Close => cx.emit(SettingsPaneEvent::Close),
            SettingsAction::SignInProvider(provider) => {
                self.app
                    .update(cx, |app, cx| app.login_provider(provider.clone(), cx));
            }
            SettingsAction::SaveApiKey { provider, key } => {
                self.app.update(cx, |app, cx| {
                    app.save_provider_api_key(provider.clone(), key.clone(), cx);
                });
            }
            SettingsAction::SaveCustomProvider { draft, is_new } => {
                self.app.update(cx, |app, cx| {
                    app.save_custom_provider(draft.clone(), *is_new, cx);
                });
            }
            SettingsAction::SaveProviderOverrides(draft) => {
                self.app.update(cx, |app, cx| {
                    app.save_provider_overrides(draft.clone(), cx);
                });
            }
            SettingsAction::SignOutProvider(provider) => {
                self.app
                    .update(cx, |app, cx| app.logout_provider(provider.clone(), cx));
            }
            SettingsAction::CheckProviderAuth => {
                self.app.update(cx, |app, cx| {
                    app.list_auth(cx);
                    app.list_models(cx);
                });
            }
            SettingsAction::Command(cmd) => {
                let line = if cmd.starts_with('/') {
                    (*cmd).to_owned()
                } else {
                    format!("/{cmd}")
                };
                cx.emit(SettingsPaneEvent::Close);
                self.app
                    .update(cx, |app, cx| app.submit_prompt(line, Vec::new(), false, cx));
            }
            SettingsAction::NetworkRefresh => {
                self.app.update(cx, |app, cx| {
                    app.dispatch_ui_action(Action::Send(Request::NetworkStatus), cx);
                });
            }
            SettingsAction::TelemetryRefresh => self.send_update(Request::TelemetryStatus, cx),
            SettingsAction::TelemetryNewId => self.send_update(Request::TelemetryNewId, cx),
            SettingsAction::TelemetryDeleteData => {
                self.send_update(Request::TelemetryDeleteData, cx);
            }
            SettingsAction::DiskRefresh => self.send_update(Request::DiskUsage, cx),
            SettingsAction::DiskClearCache => self.send_update(Request::DiskClearCache, cx),
            SettingsAction::DiskDeleteOldLogs => {
                self.send_update(Request::DiskDeleteOldLogs, cx);
            }
            SettingsAction::UpdateRefresh => self.send_update(Request::UpdateStatus, cx),
            SettingsAction::UpdateCheck => self.send_update(Request::UpdateCheck, cx),
            SettingsAction::UpdateInstall => self.send_update(Request::UpdateInstall, cx),
            SettingsAction::RemoteRefresh => self.send_remote(Request::RemoteStatus, cx),
            SettingsAction::RemoteStartPairing => {
                self.send_remote(Request::RemoteStartPairing, cx);
            }
            SettingsAction::RemoteCancelPairing => {
                self.send_remote(Request::RemoteCancelPairing, cx);
            }
            SettingsAction::RemoteRename { device, name } => self.send_remote(
                Request::RemoteRenameDevice {
                    device: device.clone(),
                    name: name.clone(),
                },
                cx,
            ),
            SettingsAction::RemoteRevoke { device } => self.send_remote(
                Request::RemoteRevokeDevice {
                    device: device.clone(),
                },
                cx,
            ),
            SettingsAction::NetworkRetest => {
                self.app.update(cx, |app, cx| {
                    app.dispatch_ui_action(Action::Send(Request::NetworkRetest), cx);
                });
            }
            SettingsAction::MemoryRefresh => {
                self.app
                    .update(cx, |app, cx| app.send_memory_op(MemoryOp::Status, cx));
            }
            SettingsAction::MemoryDownload => {
                self.app.update(cx, |app, cx| {
                    app.send_memory_op(MemoryOp::Download { model: None }, cx);
                });
            }
            SettingsAction::MemoryReindex => {
                self.app
                    .update(cx, |app, cx| app.send_memory_op(MemoryOp::Reindex, cx));
            }
            SettingsAction::MemoryCancel { job_id } => {
                let job_id = *job_id;
                self.app.update(cx, |app, cx| {
                    app.send_memory_op(MemoryOp::Cancel { job_id }, cx);
                });
            }
            SettingsAction::SandboxRefresh => {
                self.app.update(cx, |app, cx| {
                    app.dispatch_ui_action(Action::Send(Request::SandboxStatus), cx);
                });
            }
            SettingsAction::SandboxApprove { sha256 } => {
                let sha256 = sha256.clone();
                self.app.update(cx, |app, cx| {
                    app.dispatch_ui_action(Action::Send(Request::SandboxApprove { sha256 }), cx);
                });
            }
            SettingsAction::SandboxRevoke => {
                self.app.update(cx, |app, cx| {
                    app.dispatch_ui_action(Action::Send(Request::SandboxRevoke), cx);
                });
            }
            SettingsAction::SetProviderProxy { provider, value } => {
                self.app.update(cx, |app, cx| match value {
                    Some(raw) => app.update_setting(
                        format!("providers.{provider}.proxy"),
                        toml::Value::String(raw.clone()),
                        cx,
                    ),
                    None => {
                        let key =
                            proxy_reset_key(provider, app.core.config.providers.get(provider));
                        app.reset_setting(key, cx);
                    }
                });
            }
            SettingsAction::Theme(action) => self.on_theme_action(action, cx),
            SettingsAction::SetModelPickerView(view) => {
                self.app.update(cx, |app, _| app.set_picker_view(*view));
            }
            SettingsAction::EditProvider(_)
            | SettingsAction::AddCustomProvider
            | SettingsAction::EditMcpServer(_)
            | SettingsAction::AddMcpServer
            | SettingsAction::ImportMcp
            | SettingsAction::RestartDaemon
            | SettingsAction::OpenDaemonLog
            | SettingsAction::RemoveRule { .. } => {
                self.app.update(cx, |app, cx| {
                    app.core.push_toast(
                        ToastLevel::Info,
                        t!("settings-pane-toast-edit-config"),
                        None,
                        Instant::now(),
                    );
                    cx.emit(AppUpdate {
                        toasts: true,
                        chrome: true,
                        ..AppUpdate::default()
                    });
                    cx.notify();
                });
            }
        }
    }

    /// Routes the theme page's actions to the app model.
    fn on_theme_action(&mut self, action: &ThemeAction, cx: &mut Context<Self>) {
        match action {
            ThemeAction::Preview(id) => {
                self.app
                    .update(cx, |app, cx| app.preview_theme(id.as_deref(), cx));
            }
            ThemeAction::OpenFolder => {
                self.app.update(cx, |app, cx| app.open_themes_folder(cx));
            }
            ThemeAction::Export => {
                self.app.update(cx, |app, cx| app.export_current_theme(cx));
            }
            ThemeAction::ImportZed => {
                self.app.update(cx, |app, cx| app.import_zed_theme(cx));
            }
            ThemeAction::PageChanged => self.sync_theme_page(cx),
        }
    }
}

impl Render for SettingsPane {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.view.clone()
    }
}

/// The page's input from the app, with the shortcut list of what is bound in this app.
fn settings_input(
    app: &Entity<AppModel>,
    tab: SettingsTab,
    cx: &App,
) -> crate::views::SettingsInput {
    let mut input = build_settings_input(app.read(cx), tab);
    input.shortcuts = super::keymap::shortcuts(cx);
    input
}
