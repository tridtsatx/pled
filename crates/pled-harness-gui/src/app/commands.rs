//! Prompt, turn, permission, question, model, effort, and mode commands on [`AppModel`].

use std::path::PathBuf;
use std::time::Instant;

use gpui::Context;
use pled_harness_app::action::Action;
use pled_harness_app::commands::{CommandEffect, execute as execute_slash_command};
use pled_harness_app::state::{PermExplain, set_fusion_action};
use pled_harness_config::toml;
use pled_harness_i18n::t;
use pled_harness_types::{
    Attach, Effort, FusionChoice, Mode, ModelRoute, PermissionDecision, PermissionId,
    QuestionAnswer, QuestionId, Request, ToastLevel,
};

use crate::composer::{ComposerFile, ComposerImage};
use crate::overlays::models::ModelUseFor;

use super::file_plan::{plan_files, plan_images, ready_files, ready_images};
use super::{AppModel, AppUpdate, RestoredDraft};

/// Per-image byte cap matching `pled_harness_image::prepare::MAX_INPUT_BYTES` (16 MiB).
pub const MAX_IMAGE_INPUT_BYTES: usize = 16 * 1024 * 1024;

/// Total raw image bytes per submitted message (50 MiB).
pub const MAX_TOTAL_IMAGE_BYTES: usize = 50 * 1024 * 1024;

impl AppModel {
    /// Submits a user prompt (slash command, `!bash`, normal message, or steer while busy).
    pub fn submit_prompt(
        &mut self,
        text: String,
        images: Vec<ComposerImage>,
        steer: bool,
        cx: &mut Context<Self>,
    ) {
        self.submit_prompt_with_files(text, images, Vec::new(), steer, cx);
    }

    /// [`Self::submit_prompt`] for a message that also attaches files and folders. The daemon
    /// gets a reference to each, never its content. In a remote window the files are uploaded
    /// to the host first and the message goes out when it holds them all.
    pub fn submit_prompt_with_files(
        &mut self,
        text: String,
        images: Vec<ComposerImage>,
        files: Vec<ComposerFile>,
        steer: bool,
        cx: &mut Context<Self>,
    ) {
        self.submit_prompt_inner(text, images, files, steer, false, cx);
    }

    /// Sends a prompt immediately via `Action::SendNow` (picked up at the next step mid-turn).
    pub fn send_prompt_now_with_files(
        &mut self,
        text: String,
        images: Vec<ComposerImage>,
        files: Vec<ComposerFile>,
        cx: &mut Context<Self>,
    ) {
        self.submit_prompt_inner(text, images, files, false, true, cx);
    }

    /// Pops the oldest queued message and delivers it immediately via `Action::SendNow`.
    pub fn send_queued_prompt_now(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.core.session.input.queue_pop_front() else {
            return;
        };
        let request = prompt.into_request();
        let mut update = AppUpdate::default();
        self.dispatch_ui_action_into(Action::SendNow(request), &mut update);
        update.transcript = true;
        update.chrome = true;
        cx.emit(update);
        cx.notify();
    }

    fn submit_prompt_inner(
        &mut self,
        text: String,
        images: Vec<ComposerImage>,
        files: Vec<ComposerFile>,
        steer: bool,
        send_now: bool,
        cx: &mut Context<Self>,
    ) {
        let trimmed = text.trim();
        let original_draft = RestoredDraft {
            text: text.clone(),
            images: images.clone(),
            files: files.clone(),
        };
        let is_remote = self.remote.is_some();
        let images = super::remote::images_for_host(images, is_remote);
        let (image_slots, image_warnings) = plan_images(images, is_remote);
        let mut update = AppUpdate::default();
        let now = Instant::now();
        if self.clear_toasts() {
            update.toasts = true;
        }
        for warning in image_warnings {
            self.core.push_toast(ToastLevel::Warn, warning, None, now);
            update.toasts = true;
        }
        if trimmed.is_empty() && image_slots.is_empty() && files.is_empty() {
            if !update.is_empty() {
                cx.emit(update);
                cx.notify();
            }
            return;
        }

        let plain = image_slots.is_empty() && files.is_empty();
        if plain && trimmed.starts_with('/') {
            let effects = execute_slash_command(&mut self.core, trimmed);
            for effect in effects {
                match effect {
                    CommandEffect::Action(action) => {
                        self.dispatch_ui_action_into(action, &mut update);
                    }
                    CommandEffect::Ui(ui_cmd) => {
                        if matches!(ui_cmd, pled_harness_app::commands::UiCommand::SessionLeft) {
                            self.clear_fetched();
                            self.peek_cache.clear();
                            self.in_flight_drafts.clear();
                            update.session_reset = true;
                        }
                        update.ui_commands.push(ui_cmd);
                    }
                }
            }
            update.transcript = true;
            update.chrome = true;
            cx.emit(update);
            cx.notify();
            return;
        }

        if plain
            && let Some(cmd) = trimmed.strip_prefix('!')
            && !cmd.trim().is_empty()
        {
            // The GUI has no terminal to hand over, so interactive commands are refused.
            if pled_harness_app::bash::is_interactive(cmd) {
                self.core.push_toast(
                    ToastLevel::Warn,
                    t!("shell-toast-needs-terminal-title"),
                    Some(t!(
                        "shell-toast-needs-terminal-body",
                        command = cmd.trim().trim_start_matches('!').trim()
                    )),
                    Instant::now(),
                );
                update.toasts = true;
                cx.emit(update);
                cx.notify();
                return;
            }
            self.dispatch_ui_action_into(
                Action::RunBashCaptured {
                    command: cmd.trim().to_owned(),
                },
                &mut update,
            );
            update.transcript = true;
            cx.emit(update);
            cx.notify();
            return;
        }

        let _ = steer;
        if self.awaiting_model() {
            self.core.push_toast(
                ToastLevel::Error,
                t!("shell-toast-no-model-title"),
                Some(t!("shell-toast-no-model-body")),
                Instant::now(),
            );
            update.restored_drafts.push(original_draft);
            update.toasts = true;
            update.chrome = true;
            cx.emit(update);
            cx.notify();
            return;
        }
        let file_slots = plan_files(files, is_remote);
        let msg_id = format!("gui-{}", pled_harness_types::ids::ClientId::generate());
        self.record_in_flight_draft(msg_id.clone(), original_draft);
        let mut request = Request::UserMessage {
            text,
            images: Vec::new(),
            message_id: Some(msg_id),
            attachments: Vec::new(),
            files: Vec::new(),
        };
        match (ready_images(&image_slots), ready_files(&file_slots)) {
            (Some(ready_imgs), Some(ready)) => {
                if let Request::UserMessage { images, files, .. } = &mut request {
                    *images = ready_imgs;
                    *files = ready;
                }
                let action = if send_now {
                    Action::SendNow(request)
                } else {
                    Action::Send(request)
                };
                self.dispatch_ui_action_into(action, &mut update);
            }
            _ => self.send_after_uploads(request, image_slots, file_slots, send_now, &mut update),
        }
        update.transcript = true;
        update.chrome = true;
        cx.emit(update);
        cx.notify();
    }

    /// Interrupts the main agent's running turn (or cancels an active `!cmd` bash run).
    pub fn interrupt(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.core.session.running_bash.take() {
            let _ = cancel.send(());
            self.core.push_toast(
                ToastLevel::Info,
                t!("shell-toast-command-cancelled"),
                None,
                Instant::now(),
            );
            cx.emit(AppUpdate {
                toasts: true,
                chrome: true,
                ..AppUpdate::default()
            });
            cx.notify();
            return;
        }
        self.dispatch_ui_action(Action::Send(Request::Interrupt), cx);
    }

    /// Stops every live agent in the session.
    pub fn interrupt_all(&mut self, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::InterruptAll), cx);
    }

    /// Sends a user permission decision (`AllowOnce`, `AllowSession`, `AllowProject`, `Deny`).
    pub fn reply_permission(
        &mut self,
        permission: PermissionId,
        decision: PermissionDecision,
        reason: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_ui_action(
            Action::Send(Request::PermissionReply {
                permission,
                decision,
                reason,
            }),
            cx,
        );
    }

    /// Requests an aux-model risk explanation for a pending permission request.
    pub fn explain_permission(&mut self, permission: PermissionId, cx: &mut Context<Self>) {
        self.core
            .session
            .transcript
            .set_perm_explain(&permission, &PermExplain::Requested);
        self.dispatch_ui_action(Action::Send(Request::ExplainPermission { permission }), cx);
        cx.emit(AppUpdate {
            transcript: true,
            ..AppUpdate::default()
        });
        cx.notify();
    }

    /// Answers a pending model question.
    pub fn answer_question(
        &mut self,
        question: QuestionId,
        answer: QuestionAnswer,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_ui_action(
            Action::Send(Request::AnswerQuestion { question, answer }),
            cx,
        );
    }

    /// Applies a model (and optional effort) choice from the model picker or onboarding flow.
    pub fn apply_model_selection(
        &mut self,
        route: ModelRoute,
        effort: Option<Effort>,
        use_for: ModelUseFor,
        cx: &mut Context<Self>,
    ) {
        let mut update = AppUpdate::default();
        if self.clear_toasts() {
            update.toasts = true;
        }
        match use_for {
            ModelUseFor::Session => {
                let effective_effort = if self.is_beginner_mode() {
                    self.beginner_effort_for_route(&route)
                } else {
                    effort
                };
                // Keep `self.core.onboarding` intact until `fold_attach_finished` succeeds so
                // `finish_onboarding()` persists `prefs.model` and keeps onboarding active on error.
                if let Some(attach) = self.core.onboarding_attach(&route, effective_effort) {
                    self.dispatch_ui_action_into(Action::SwitchSession { attach }, &mut update);
                    update.chrome = true;
                    cx.emit(update);
                    cx.notify();
                    return;
                }
                self.dispatch_ui_action_into(
                    pled_harness_app::action::prompt_batch_action(
                        pled_harness_app::state::PromptBatch {
                            requests: match effective_effort {
                                Some(eff) => {
                                    vec![
                                        Request::SetModel(route),
                                        Request::SetEffort { effort: eff },
                                    ]
                                }
                                None => vec![Request::SetModel(route)],
                            },
                        },
                    ),
                    &mut update,
                );
                update.chrome = true;
                cx.emit(update);
                cx.notify();
            }
            ModelUseFor::Subagents
            | ModelUseFor::Compaction
            | ModelUseFor::Voice
            | ModelUseFor::Image
            | ModelUseFor::Video => {
                if !update.is_empty() {
                    cx.emit(update);
                    cx.notify();
                }
                if let Some(key) = use_for.setting_key() {
                    self.update_setting(key, toml::Value::String(route.to_string()), cx);
                }
            }
        }
    }

    /// Turns Devin Fusion on with the picker's Lead and Sidekick pair.
    pub fn apply_fusion_selection(&mut self, choice: FusionChoice, cx: &mut Context<Self>) {
        let mut update = AppUpdate::default();
        if self.clear_toasts() {
            update.toasts = true;
        }
        for action in self.core.fusion_switch_actions(choice) {
            self.dispatch_ui_action_into(action, &mut update);
        }
        update.chrome = true;
        cx.emit(update);
        cx.notify();
    }

    /// Turns Devin Fusion off; the session stays on the lead's model.
    pub fn turn_off_fusion(&mut self, cx: &mut Context<Self>) {
        let mut update = AppUpdate::default();
        if self.clear_toasts() {
            update.toasts = true;
        }
        for action in self.core.fusion_off_actions() {
            self.dispatch_ui_action_into(action, &mut update);
        }
        update.chrome = true;
        cx.emit(update);
        cx.notify();
    }

    /// Completes first-run onboarding by attaching a new session in `folder` with `route`,
    /// preserving `self.core.onboarding` until the attach succeeds so `finish_onboarding()`
    /// persists the chosen model in prefs. With `fusion` the session goes into Fusion with
    /// that pair once it exists (`route` is then the lead).
    pub fn complete_onboarding_session(
        &mut self,
        folder: PathBuf,
        route: ModelRoute,
        fusion: Option<FusionChoice>,
        cx: &mut Context<Self>,
    ) {
        self.core.cwd = folder.clone();
        let mut update = AppUpdate::default();
        if self.clear_toasts() {
            update.toasts = true;
        }
        let locked_effort = self
            .is_beginner_mode()
            .then(|| self.beginner_effort_for_route(&route))
            .flatten();
        let attach = match self.core.onboarding.as_ref() {
            Some(Attach::New { effort, mode, .. }) => Attach::New {
                cwd: folder,
                model: Some(route),
                effort: locked_effort.or(*effort),
                mode: *mode,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            _ => {
                let mut attach = self.core.new_session_attach(folder, Some(route));
                if let (Attach::New { effort, .. }, Some(locked)) = (&mut attach, locked_effort) {
                    *effort = Some(locked);
                }
                attach
            }
        };
        self.dispatch_ui_action_into(Action::SwitchSession { attach }, &mut update);
        if let Some(choice) = fusion {
            // No session yet: the request waits in the pending queue and rides the attach.
            self.dispatch_ui_action_into(set_fusion_action(Some(choice)), &mut update);
        }
        update.chrome = true;
        cx.emit(update);
        cx.notify();
    }

    /// Changes the session reasoning effort level (no-op while Beginner Mode locks effort).
    pub fn set_effort(&mut self, effort: Effort, cx: &mut Context<Self>) {
        if self.is_beginner_mode() {
            return;
        }
        self.dispatch_ui_action(Action::Send(Request::SetEffort { effort }), cx);
    }

    /// Changes cache-safe automatic reasoning effort mode (`off` | `decider` | `self_tool`).
    pub fn set_auto_effort(
        &mut self,
        mode: pled_harness_types::AutoEffortMode,
        cx: &mut Context<Self>,
    ) {
        if self.is_beginner_mode() {
            return;
        }
        self.dispatch_ui_action(Action::Send(Request::SetAutoEffort { mode }), cx);
    }

    /// Cycles reasoning effort across the model's supported levels (or `Effort::ALL`).
    pub fn cycle_effort(&mut self, cx: &mut Context<Self>) {
        if self.is_beginner_mode() {
            return;
        }
        let current = self.core.effort();
        let next = if let Some(supported) = self.core.supported_efforts() {
            if supported.is_empty() {
                self.core.push_toast(
                    ToastLevel::Info,
                    t!("shell-toast-no-effort-control"),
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
            let idx = supported
                .iter()
                .position(|e| *e == current)
                .map(|i| (i + 1) % supported.len())
                .unwrap_or(0);
            supported[idx]
        } else {
            let idx = Effort::ALL
                .iter()
                .position(|e| *e == current)
                .map(|i| (i + 1) % Effort::ALL.len())
                .unwrap_or(0);
            Effort::ALL[idx]
        };
        self.set_effort(next, cx);
    }

    /// Sets permission/behavior mode explicitly.
    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::SetMode { mode }), cx);
    }

    /// Cycles mode (`Build -> Auto -> Plan -> Bypass -> Build`).
    pub fn cycle_mode(&mut self, cx: &mut Context<Self>) {
        let next = self.core.mode().next();
        self.set_mode(next, cx);
    }

    /// Toggles the favourite flag for a model route and persists it through the daemon.
    pub fn toggle_model_favorite(
        &mut self,
        route: ModelRoute,
        favorite: bool,
        cx: &mut Context<Self>,
    ) {
        let key = route.to_string();
        let flags = {
            let entry = self.core.model_flags.entry(key.clone()).or_default();
            entry.favorite = favorite;
            *entry
        };
        if !flags.favorite && !flags.zdr_capable {
            self.core.model_flags.remove(&key);
        }
        self.core.save_pref_model_flags();
        self.dispatch_ui_action(
            Action::Send(Request::SetModelFlag { model: key, flags }),
            cx,
        );
        cx.emit(AppUpdate {
            models: true,
            ..AppUpdate::default()
        });
        cx.notify();
    }

    /// Refreshes the provider model catalog from the daemon.
    pub fn refresh_models(&mut self, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::RefreshModels), cx);
    }

    /// Requests the current model list from the daemon.
    pub fn list_models(&mut self, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::ListModels), cx);
    }

    /// Requests provider authentication status from the daemon.
    pub fn list_auth(&mut self, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::ListAuth), cx);
    }

    /// Starts the daemon's provider sign-in flow (no-op for `external_cli` loop transports).
    pub fn login_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        if self
            .core
            .auth_providers
            .iter()
            .any(|p| p.id == provider && p.auth_kind == "external_cli")
        {
            return;
        }
        self.dispatch_ui_action(Action::Send(Request::Login { provider }), cx);
    }

    /// Signs out of a provider.
    pub fn logout_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        self.dispatch_ui_action(
            Action::Send(Request::Logout {
                provider,
                label: None,
            }),
            cx,
        );
    }
}
