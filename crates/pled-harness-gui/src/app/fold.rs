//! Event & background response folding for [`AppModel`], orchestrating `pled-harness-app` reducers,
//! follow-up actions, resync barriers, and preferences persistence.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use gpui::Context;
use pled_harness_app::action::Action;
use pled_harness_app::state::{Connection, RESYNC_DEBOUNCE_MS};
use pled_harness_client::{Client, ClientEvent};
use pled_harness_i18n::t;
use pled_harness_types::{Event, LoginStage, Reply, Request, SessionId, ToastLevel};

use super::TaskTail;
use super::hooks::{self, GuiAppHooks, GuiBg, GuiBgResponse, HookEffects};
use super::observe::mark_bg_dirty;
use super::{AppModel, AppUpdate};

impl AppModel {
    pub(crate) fn fold_client_event(
        &mut self,
        ev: ClientEvent,
        now: Instant,
        update: &mut AppUpdate,
    ) {
        self.observe_client_event_for_gui(&ev, update);

        let global_resync = matches!(&ev, ClientEvent::ResyncNeeded { .. });
        let snapshot_landed = matches!(&ev, ClientEvent::Snapshot { .. });
        let auth_completed = matches!(
            &ev,
            ClientEvent::Event {
                event: Event::AuthUpdated(_)
                    | Event::LoginProgress {
                        stage: LoginStage::Done { .. },
                        ..
                    },
                ..
            }
        );
        let reset_deferred = matches!(
            &ev,
            ClientEvent::Disconnected { .. } | ClientEvent::Reconnecting { .. }
        );
        let had_pending_attach = self.core.pending_attach.is_some();

        let suppress_visible_turn_toast = matches!(
            &ev,
            ClientEvent::Event {
                context,
                event: Event::TurnEnded {
                    agent,
                    stop: pled_harness_types::TurnStop::Failed { .. },
                    ..
                },
                ..
            } if self.is_visible_session_turn_error(context, agent)
        );
        let other_session_turn_error = match &ev {
            ClientEvent::Event {
                context,
                event:
                    Event::TurnEnded {
                        stop: pled_harness_types::TurnStop::Failed { message },
                        ..
                    },
                ..
            } if self.is_other_session_event(context) => Some(message.clone()),
            _ => None,
        };
        let is_snapshot_event = matches!(&ev, ClientEvent::Snapshot { .. });
        let saved_toasts =
            (suppress_visible_turn_toast || is_snapshot_event).then(|| self.core.toasts.clone());

        let mut gui_hooks = GuiAppHooks::new(self.hook_context());
        let snapshot_applied = self.core.apply_client_event_with(ev, now, &mut gui_hooks);
        self.apply_hook_effects(gui_hooks.effects, update);

        if suppress_visible_turn_toast && let Some(prev) = saved_toasts {
            self.core.toasts = prev;
        } else if is_snapshot_event
            && snapshot_applied
            && let Some(prev) = saved_toasts
        {
            // Drop any buffered `turn failed` toast replayed for the newly visible session;
            // the snapshot transcript already carries the inline notice.
            let prev_len = prev.len();
            self.core.toasts.retain(|t| {
                !(t.level == ToastLevel::Error
                    && (t.title == "turn failed" || t.title == t!("shell-toast-turn-failed")))
                    || prev.iter().any(|old| old == t)
            });
            if self.core.toasts.len() == prev_len && self.core.toasts == prev {
                update.toasts = false;
            }
        }
        if let Some(message) = other_session_turn_error {
            self.core.push_toast(
                ToastLevel::Error,
                t!("shell-toast-turn-failed"),
                Some(message),
                now,
            );
            update.toasts = true;
        }

        if reset_deferred && snapshot_applied {
            self.core.session.cancel_deferred_work();
            hooks::clear_list_loading(&mut self.core);
        }
        if self.core.session.has_retry_request() {
            self.drain_failed_retries(true, now, update);
        }

        let Some(client) = self.client.clone() else {
            return;
        };

        if auth_completed && (self.core.onboarding.is_some() || self.core.models.is_empty()) {
            let ctx = self.hook_context();
            let effects = hooks::dispatch_action(
                Action::Send(Request::ListModels),
                &mut self.core,
                &client,
                &self.bg_tx,
                ctx,
            );
            self.apply_hook_effects(effects, update);
        }

        hooks::dispatch_pending_attach_retry(&mut self.core, &client, &self.bg_tx);

        // A reconnect found the attached session gone: open a new one instead.
        if let Some(attach) = self.core.take_attach_fallback() {
            let ctx = self.hook_context();
            let effects = hooks::dispatch_action(
                Action::SwitchSession { attach },
                &mut self.core,
                &client,
                &self.bg_tx,
                ctx,
            );
            self.apply_hook_effects(effects, update);
            update.chrome = true;
            update.toasts = true;
        }

        let reconnect_boundary =
            snapshot_landed && snapshot_applied && self.core.take_reconnect_snapshot_boundary();

        if let Some(action) = hooks::take_resync_action(&mut self.core, now) {
            let ctx = self.hook_context();
            let effects = hooks::dispatch_action(action, &mut self.core, &client, &self.bg_tx, ctx);
            self.apply_hook_effects(effects, update);
        }

        for action in hooks::take_global_resync_actions(
            &mut self.core,
            (global_resync && snapshot_applied) || reconnect_boundary,
        ) {
            let ctx = self.hook_context();
            let effects = hooks::dispatch_global_refresh_action(
                action,
                &mut self.core,
                &client,
                &self.bg_tx,
                ctx,
            );
            self.apply_hook_effects(effects, update);
        }

        let ctx = self.hook_context();
        let (snap_actions, snap_effects) = hooks::snapshot_actions_after_apply(
            &mut self.core,
            ctx,
            had_pending_attach,
            snapshot_landed,
            snapshot_applied,
        );
        self.apply_hook_effects(snap_effects, update);
        for action in snap_actions {
            let ctx = self.hook_context();
            let effects = hooks::dispatch_action(action, &mut self.core, &client, &self.bg_tx, ctx);
            self.apply_hook_effects(effects, update);
        }

        self.drain_queued_prompts(&client, update);
        if snapshot_applied || update.models || update.chrome {
            self.enforce_beginner_effort(update);
        }
    }

    pub(crate) fn fold_bg_response(
        &mut self,
        bg: GuiBg,
        now: Instant,
        update: &mut AppUpdate,
        cx: &mut Context<Self>,
    ) {
        if let GuiBg::Frontend(gui_bg) = bg {
            self.fold_gui_bg(gui_bg, now, update, cx);
            return;
        }
        mark_bg_dirty(&bg, update);

        let succeeded_msg_id = match &bg {
            pled_harness_app::app::BgResponse::UserMessageDone {
                ticket,
                result: Ok(Reply::Ok),
                ..
            } => match &ticket.request {
                Request::UserMessage { message_id, .. } => message_id.clone(),
                _ => None,
            },
            pled_harness_app::app::BgResponse::UserMessageStepDone {
                request: Request::UserMessage { message_id, .. },
                result: Ok(Reply::Ok),
                ..
            } => message_id.clone(),
            _ => None,
        };
        let ctx = self.hook_context();
        let (actions, effects) = hooks::handle_core_bg_response(bg, &mut self.core, ctx);
        self.apply_hook_effects(effects, update);
        if succeeded_msg_id.is_some() {
            let _ = self.take_in_flight_draft(succeeded_msg_id.as_deref());
        }
        if self.core.session.has_retry_request() {
            self.drain_failed_retries(false, now, update);
        }

        if update.sessions && !self.core.sessions.is_empty() {
            let known: HashSet<SessionId> =
                self.core.sessions.iter().map(|s| s.id.clone()).collect();
            self.session_statuses.prune_to(&known);
        }

        let Some(client) = self.client.clone() else {
            return;
        };
        hooks::dispatch_pending_attach_retry(&mut self.core, &client, &self.bg_tx);
        for action in actions {
            let ctx = self.hook_context();
            let act_effects =
                hooks::dispatch_action(action, &mut self.core, &client, &self.bg_tx, ctx);
            self.apply_hook_effects(act_effects, update);
        }
        self.drain_queued_prompts(&client, update);
        if update.models || update.chrome {
            self.enforce_beginner_effort(update);
        }
    }

    fn fold_gui_bg(
        &mut self,
        gui_bg: GuiBgResponse,
        now: Instant,
        update: &mut AppUpdate,
        cx: &mut Context<Self>,
    ) {
        match gui_bg {
            GuiBgResponse::ToolCallDetails {
                context,
                call_id,
                result,
            } => {
                if self.core.session_context() != context {
                    self.tool_details.fail_fetch(&call_id);
                    return;
                }
                match result {
                    Ok(Reply::ToolCallDetails { details }) => {
                        self.tool_details.insert(details);
                        update.transcript = true;
                    }
                    Ok(Reply::Error { message }) => {
                        self.tool_details.fail_fetch(&call_id);
                        self.core.push_toast(
                            ToastLevel::Warn,
                            t!("shell-toast-tool-details-failed"),
                            Some(message),
                            now,
                        );
                        update.toasts = true;
                    }
                    Ok(_) | Err(_) => {
                        self.tool_details.fail_fetch(&call_id);
                    }
                }
            }
            GuiBgResponse::ToolOutputPage {
                context,
                call_id,
                result,
            } => {
                if self.core.session_context() != context {
                    return;
                }
                let Some(viewer) = self
                    .output_viewer
                    .as_mut()
                    .filter(|viewer| viewer.call_id == call_id)
                else {
                    return;
                };
                match result {
                    Ok(Reply::ToolOutputPage { page }) => {
                        viewer.apply(page);
                    }
                    Ok(Reply::Error { message }) => viewer.fail(message),
                    Ok(_) => viewer.fail(t!("shell-error-unexpected-reply")),
                    Err(error) => viewer.fail(error.to_string()),
                }
                update.panel = true;
                update.rail = true;
            }
            GuiBgResponse::PathStats {
                context,
                asked,
                result,
            } => {
                if self.core.session_context() == context {
                    self.fold_path_stats(asked, result, update);
                }
            }
            GuiBgResponse::PathPage {
                context,
                asked,
                result,
            } => {
                if self.core.session_context() == context {
                    self.fold_path_page(&asked, result, update);
                }
            }
            GuiBgResponse::TaskTail {
                context,
                task,
                result,
            } => {
                if self.core.session_context() != context {
                    self.task_tails.fail_fetch(&task);
                    return;
                }
                match result {
                    Ok(Reply::TaskOutput { lines, .. }) => {
                        self.task_tails.insert(task, TaskTail::from_lines(&lines));
                        update.transcript = true;
                    }
                    Ok(Reply::Error { message }) => {
                        self.task_tails.mark_unavailable(task, Some(message));
                        update.transcript = true;
                    }
                    Ok(_) => {
                        self.task_tails.mark_unavailable(task, None);
                        update.transcript = true;
                    }
                    Err(err) => {
                        self.task_tails
                            .mark_unavailable(task, Some(err.to_string()));
                        update.transcript = true;
                    }
                }
            }
            GuiBgResponse::PeekHistory {
                context,
                agent,
                result,
            } => {
                if self.core.session_context() != context {
                    return;
                }
                if let Ok(Reply::History { items, .. }) = result {
                    self.peek_cache.set_items(&agent, items);
                    update.peek = true;
                }
            }
            GuiBgResponse::ConfigUpdated {
                config,
                notice,
                is_error,
            } => {
                self.core.config = *config;
                // A new `ui.language` redraws every window in it; nothing else reads the file.
                if pled_harness_app::language::apply(
                    &self.core.paths,
                    &self.core.config.ui.language,
                ) {
                    cx.refresh_windows();
                }
                let next_theme = self.core.config.gui.theme_name().to_owned();
                if next_theme != self.theme_rt.active_id {
                    self.apply_theme_name(&next_theme, update, cx);
                }
                crate::auto_copy::set(self.core.config.ui.auto_copy, cx);
                if let Some(msg) = notice {
                    self.core.push_toast(
                        if is_error {
                            ToastLevel::Error
                        } else {
                            ToastLevel::Info
                        },
                        msg,
                        None,
                        now,
                    );
                    update.toasts = true;
                }
                update.settings = true;
                update.transcript = true;
                update.chrome = true;
                self.enforce_beginner_effort(update);
            }
            GuiBgResponse::FirstRunConfig(check) => {
                if self.needs_first_run() {
                    self.core.config_notice_shown = check;
                    update.settings = true;
                }
            }
            GuiBgResponse::StartupCacheLoaded { snapshot } => {
                let start_ms = self.core.session_start_ms;
                pled_harness_app::cache::apply_snapshot(&mut self.core, snapshot, start_ms);
                update.sessions = true;
                update.models = true;
                update.auth = true;
                update.settings = true;
            }
            GuiBgResponse::UploadsDone {
                context,
                request,
                host,
                send_now,
                result,
            } => self.fold_uploads_done(
                super::file_upload::UploadsDone {
                    context,
                    request: *request,
                    host,
                    send_now,
                    result,
                },
                now,
                update,
            ),
            GuiBgResponse::RemoteLatest { result } => {
                self.open_remote_latest(result, now, update);
            }
            GuiBgResponse::VoiceReady { trigger, result } => {
                self.fold_voice_ready(trigger, result, now, update);
            }
            GuiBgResponse::VoiceLevel {
                stream_id,
                level,
                bytes,
            } => {
                self.fold_voice_level(stream_id, level, bytes, update);
            }
            GuiBgResponse::VoiceVad {
                stream_id,
                silence_progress,
                end_of_utterance,
            } => {
                self.fold_voice_vad(stream_id, silence_progress, end_of_utterance, update, cx);
            }
            GuiBgResponse::VoiceChunkFailed { stream_id, message } => {
                self.fold_voice_chunk_failed(stream_id, message, now, update);
            }
            GuiBgResponse::VoiceFinished { stream_id, result } => {
                self.fold_voice_finished(stream_id, result, now, update, cx);
            }
            GuiBgResponse::SetupApplied {
                reports,
                config,
                default_model,
                default_effort,
            } => self.fold_setup_applied(
                super::setup::SetupApplied {
                    reports,
                    config,
                    default_model,
                    default_effort,
                },
                now,
                update,
                cx,
            ),
            GuiBgResponse::RuntimeStats { result } => {
                if let Ok(Reply::RuntimeStats { stats }) = result {
                    self.daemon_info.runtime_stats = Some(*stats);
                    update.settings = true;
                }
            }
            GuiBgResponse::ProviderConfigSaved { provider, result } => {
                let outcome = match result {
                    Ok(config) => {
                        self.core.config = *config;
                        update.settings = true;
                        self.list_models(cx);
                        self.list_auth(cx);
                        crate::views::AuthSaveOutcome::Saved { provider }
                    }
                    Err(message) => crate::views::AuthSaveOutcome::Failed { provider, message },
                };
                update.auth_save_outcomes.push(outcome);
            }
            GuiBgResponse::ApiKeySaved {
                provider,
                config,
                result,
            } => {
                if let Some(cfg) = config {
                    self.core.config = *cfg;
                    update.settings = true;
                }
                match result {
                    Ok(Reply::AuthStatus { providers }) => {
                        self.core.auth_providers = providers;
                        pled_harness_app::cache::write_after_reply(
                            &self.core,
                            pled_harness_app::cache::ListKind::Auth,
                        );
                        self.core.push_toast(
                            ToastLevel::Success,
                            t!("shell-toast-signed-in"),
                            Some(provider.clone()),
                            now,
                        );
                        update
                            .auth_save_outcomes
                            .push(crate::views::AuthSaveOutcome::Saved { provider });
                        update.auth = true;
                        update.settings = true;
                        update.models = true;
                        update.toasts = true;
                        if (self.core.onboarding.is_some() || self.core.models.is_empty())
                            && let Some(client) = self.client.clone()
                        {
                            let ctx = self.hook_context();
                            let effects = hooks::dispatch_action(
                                Action::Send(Request::ListModels),
                                &mut self.core,
                                &client,
                                &self.bg_tx,
                                ctx,
                            );
                            self.apply_hook_effects(effects, update);
                        }
                    }
                    Ok(Reply::Error { message }) => {
                        update
                            .auth_save_outcomes
                            .push(crate::views::AuthSaveOutcome::Failed { provider, message });
                        update.settings = true;
                    }
                    Ok(_) => {
                        update
                            .auth_save_outcomes
                            .push(crate::views::AuthSaveOutcome::Failed {
                                provider,
                                message: t!("shell-error-unexpected-daemon-reply"),
                            });
                        update.settings = true;
                    }
                    Err(err) => {
                        update
                            .auth_save_outcomes
                            .push(crate::views::AuthSaveOutcome::Failed {
                                provider,
                                message: err.to_string(),
                            });
                        update.settings = true;
                    }
                }
            }
        }
    }

    pub(crate) fn apply_hook_effects(&mut self, effects: HookEffects, update: &mut AppUpdate) {
        update.prompt_insertions.extend(effects.prompt_insertions);
        if effects.left_session || effects.context_cleared {
            self.clear_fetched();
            self.peek_cache.clear();
            self.in_flight_drafts.clear();
            update.session_reset = true;
            update.transcript = true;
            update.rail = true;
            update.panel = true;
            update.peek = true;
            update.chrome = true;
        }
        if effects.onboarding_started {
            update.onboarding_started = true;
            update.auth = true;
            if self.remote().is_none() {
                let paths = self.core.paths.clone();
                let tx = self.bg_tx.clone();
                self.rt_handle.spawn_blocking(move || {
                    let check = pled_harness_config::check(&paths);
                    let _ = tx.send(GuiBg::Frontend(GuiBgResponse::FirstRunConfig(check)));
                });
            }
        }
        if effects.sessions_changed {
            update.sessions = true;
        }
        if effects.file_index_ready {
            update.file_index = true;
        }
        if effects.history_prepended {
            update.transcript = true;
        }
        if effects.questions_active.is_some() {
            update.transcript = true;
            update.chrome = true;
            update.sessions = true;
        }
        if !effects.finished_agents.is_empty() {
            update.rail = true;
            update.peek = true;
        }
        if !effects.login_progress.is_empty() {
            update.auth = true;
            update.settings = true;
        }
        if !effects.alerts.is_empty() {
            update.pending_alerts.extend(effects.alerts);
            update.toasts = true;
        }
    }

    pub(crate) fn drain_queued_prompts(&mut self, client: &Arc<Client>, update: &mut AppUpdate) {
        if let Some(req) = self.core.drain_prompt_queue() {
            let ctx = self.hook_context();
            let effects =
                hooks::dispatch_action(Action::Send(req), &mut self.core, client, &self.bg_tx, ctx);
            self.apply_hook_effects(effects, update);
        }
        if let Some(sequence) = self.core.drain_pending_sequence()
            && let Some(action) = hooks::prompt_batch_action(sequence)
        {
            let ctx = self.hook_context();
            let effects = hooks::dispatch_action(action, &mut self.core, client, &self.bg_tx, ctx);
            self.apply_hook_effects(effects, update);
        }
    }

    pub(crate) fn flush_prefs_write(&mut self) {
        if let Some(delta) = self.core.take_prefs_write() {
            self.core.prefs_outbox.post(delta);
            let outbox = self.core.prefs_outbox.clone();
            let paths = self.core.paths.clone();
            self.rt_handle.spawn_blocking(move || outbox.flush(&paths));
        }
    }

    pub(crate) fn maybe_dispatch_resync(&mut self, now: Instant, update: &mut AppUpdate) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if let Some(action) = hooks::take_resync_action(&mut self.core, now) {
            let ctx = self.hook_context();
            let effects = hooks::dispatch_action(action, &mut self.core, &client, &self.bg_tx, ctx);
            self.apply_hook_effects(effects, update);
        }
    }

    pub(crate) fn maybe_arm_resync_wake(&mut self, now: Instant) {
        if self.resync_wake_armed
            || !self.core.session.resync_want
            || self.core.session.resync_in_flight
            || self.core.session.meta.is_none()
            || !matches!(self.core.connection, Connection::Connected)
        {
            return;
        }
        let Some(bridge) = &self.bridge else {
            return;
        };
        let delay_ms = self
            .core
            .session
            .resync_sent_at
            .map(|sent| {
                let elapsed = now.saturating_duration_since(sent).as_millis() as u64;
                RESYNC_DEBOUNCE_MS.saturating_sub(elapsed).max(16)
            })
            .unwrap_or(16);
        self.resync_wake_armed = true;
        bridge.schedule_resync_wake(delay_ms);
    }
}
