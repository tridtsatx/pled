//! Applying a shareable setup `.toml` bundle directly from the GUI (drag-and-drop or file picker).

use std::time::Instant;

use gpui::Context;
use pled_harness_app::action::Action;
use pled_harness_i18n::t;
use pled_harness_setup::{ApplyChoices, Bundle, ItemReport, Outcome};
use pled_harness_types::{Config, Effort, ModelRoute, Request, ToastLevel};

use super::hooks::{GuiBg, GuiBgResponse};
use super::{AppModel, AppUpdate};

pub(super) struct SetupApplied {
    pub(super) reports: Vec<ItemReport>,
    pub(super) config: Box<Config>,
    pub(super) default_model: Option<ModelRoute>,
    pub(super) default_effort: Option<Effort>,
}

impl AppModel {
    /// Applies a validated setup bundle off the UI thread (API keys through the daemon,
    /// defaults to `prefs.toml`, UI settings to `config.toml`), then reloads config/auth/models.
    pub fn apply_setup_bundle(&mut self, bundle: Bundle, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            self.core.push_toast(
                ToastLevel::Warn,
                t!("shell-setup-import-remote"),
                None,
                Instant::now(),
            );
            cx.emit(AppUpdate {
                toasts: true,
                ..AppUpdate::default()
            });
            cx.notify();
            return;
        }
        let client = self.client.clone();
        let paths = self.core.paths.clone();
        let tx = self.bg_tx.clone();
        self.rt_handle.spawn(async move {
            let reports =
                pled_harness_setup::apply(&bundle, &paths, ApplyChoices::default(), |req| {
                    let client = client.clone();
                    async move {
                        match client {
                            Some(cl) => cl.request(req).await.map_err(|e| e.to_string()),
                            None => Err(t!("shell-error-unexpected-daemon-reply")),
                        }
                    }
                })
                .await;
            let config = pled_harness_config::load(&paths).unwrap_or_default();
            let model_label = t!("cli-setup-item-default-model");
            let model_applied = reports
                .iter()
                .any(|r| r.item == model_label && r.outcome == Outcome::Applied);
            let default_model = if model_applied {
                bundle
                    .defaults
                    .as_ref()
                    .and_then(|d| d.model.as_deref())
                    .and_then(ModelRoute::parse_lossy)
            } else {
                None
            };
            let effort_label = t!("cli-setup-item-default-effort");
            let effort_applied = reports
                .iter()
                .any(|r| r.item == effort_label && r.outcome == Outcome::Applied);
            let default_effort = if effort_applied {
                bundle.defaults.as_ref().and_then(|d| d.effort)
            } else {
                None
            };
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::SetupApplied {
                reports,
                config: Box::new(config),
                default_model,
                default_effort,
            }));
        });
    }

    pub(super) fn fold_setup_applied(
        &mut self,
        applied: SetupApplied,
        now: Instant,
        update: &mut AppUpdate,
        cx: &mut Context<Self>,
    ) {
        let SetupApplied {
            reports,
            config,
            default_model,
            default_effort,
        } = applied;
        self.core.config = *config;
        if pled_harness_app::language::apply(&self.core.paths, &self.core.config.ui.language) {
            cx.refresh_windows();
        }
        let next_theme = self.core.config.gui.theme_name().to_owned();
        if next_theme != self.theme_rt.active_id {
            self.apply_theme_name(&next_theme, update, cx);
        }
        crate::auto_copy::set(self.core.config.ui.auto_copy, cx);
        self.last_enforced_beginner_effort = None;

        let applied = reports
            .iter()
            .filter(|r| r.outcome == Outcome::Applied)
            .count();
        let failed: Vec<&ItemReport> = reports
            .iter()
            .filter(|r| r.outcome == Outcome::Failed)
            .collect();
        let (level, title, body) = if failed.is_empty() {
            (
                ToastLevel::Success,
                t!("shell-setup-import-applied", count = applied),
                None,
            )
        } else {
            let detail = failed
                .iter()
                .map(|r| format!("{}: {}", r.item, r.detail))
                .collect::<Vec<_>>()
                .join("\n");
            let level = if applied > 0 {
                ToastLevel::Warn
            } else {
                ToastLevel::Error
            };
            (
                level,
                t!(
                    "shell-setup-import-partial",
                    applied = applied,
                    failed = failed.len()
                ),
                Some(detail),
            )
        };
        self.core.push_toast(level, title, body, now);

        self.dispatch_ui_action_into(Action::Send(Request::ListAuth), update);
        self.dispatch_ui_action_into(Action::Send(Request::ListModels), update);

        if let Some(route) = default_model {
            if self.needs_first_run() {
                let cwd = self.core.cwd();
                self.complete_onboarding_session(cwd, route, None, cx);
            } else if self.core.session.meta.is_some() {
                let effort = if self.is_beginner_mode() {
                    self.beginner_effort_for_route(&route)
                } else {
                    default_effort
                };
                self.dispatch_ui_action_into(Action::Send(Request::SetModel(route)), update);
                if let Some(effort) = effort {
                    self.dispatch_ui_action_into(
                        Action::Send(Request::SetEffort { effort }),
                        update,
                    );
                }
            }
        } else {
            self.enforce_beginner_effort(update);
        }

        update.settings = true;
        update.auth = true;
        update.models = true;
        update.chrome = true;
        update.toasts = true;
    }
}
