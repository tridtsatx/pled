//! TUI adapter over `pled_harness_app::app` orchestration.
//!
//! Supplies [`TuiAppHooks`] (bridging TUI focus, selection, attention, keymap,
//! pasted images, terminal graphics and suspended interactive bash) and
//! [`TuiBgResponse`] (inline image decode/encode jobs) so `app.rs`,
//! `app/deferred.rs` and the TUI tests call the shared orchestration cleanly.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use pled_harness_app::app::OrchestrationHooks;
use pled_harness_app::state::{ClientState, EventHooks};
use pled_harness_client::Client;
#[cfg(test)]
use pled_harness_client::ClientEventContext;
use pled_harness_types::{AgentId, ImageSource, Request};
#[cfg(test)]
use pled_harness_types::{Attach, Reply};
use tokio::sync::mpsc;

#[cfg(test)]
pub(super) use pled_harness_app::app::ReplyScope;
#[cfg(test)]
pub(super) use pled_harness_app::app::panel::begin_panel_load;
pub(super) use pled_harness_app::app::{AttachRequest, AttachRequestKind, dedup_actions};

use crate::keys::Action;
#[cfg(test)]
use crate::state::SessionContext;
use crate::state::{
    AppState, PanelTarget, RailState, TuiEventHooks, TuiRenderedDiff, TuiTranscriptRender,
};

/// Terminal-specific background jobs carried in `BgResponse::Frontend`.
pub(super) enum TuiBgResponse {
    /// An inline image decoded to half blocks off the frame path.
    InlineImage {
        key: crate::state::image_cache::ImageKey,
        decoded: crate::state::image_cache::DecodeResult,
    },
    /// File sizes chips asked for, read from metadata off the frame path.
    ImageSizes {
        sizes: Vec<(crate::state::image_cache::ImageSrc, Option<u64>)>,
    },
    /// A graphics payload encoded off the frame path.
    Graphic {
        key: crate::state::graphics::PayloadKey,
        result: crate::state::graphics::EncodeResult,
    },
    /// What a finished background task printed, for its transcript card.
    TaskOutput(Box<super::task_tails::Landed>),
}

pub(super) type BgResponse = pled_harness_app::app::BgResponse<TuiBgResponse>;

struct TuiAppHooks<'a> {
    events: TuiEventHooks<'a>,
    keymap: &'a crate::binding::Keymap,
    pasted_images: &'a mut crate::clipboard_read::PastedImages,
    graphics: &'a mut crate::state::graphics::Graphics,
    mouse: bool,
    left_active_slot: bool,
    open_onboarding_picker: bool,
    reindex_search: bool,
    copy_done: Option<(bool, usize)>,
}

impl EventHooks for TuiAppHooks<'_> {
    fn focused_panel_target(&self) -> Option<PanelTarget> {
        self.events.focused_panel_target()
    }

    fn highlighted_agent(&self, rail: &RailState) -> Option<AgentId> {
        self.events.highlighted_agent(rail)
    }

    fn files_menu_open(&self) -> bool {
        self.events.files_menu_open()
    }

    fn overlay_open(&self) -> bool {
        self.events.overlay_open()
    }

    fn on_agent_finished(&mut self, agent: &AgentId) {
        self.events.on_agent_finished(agent);
    }

    fn on_questions_active(&mut self, active: bool) {
        self.events.on_questions_active(active);
    }

    fn on_context_cleared(&mut self) {
        self.events.on_context_cleared();
    }

    fn on_alert(&mut self, kind: crate::state::AlertKind, body: &str) {
        self.events.on_alert(kind, body);
    }

    fn on_login_progress(&mut self, provider: &str, stage: &pled_harness_types::LoginStage) {
        self.events.on_login_progress(provider, stage);
    }
}

impl OrchestrationHooks for TuiAppHooks<'_> {
    type FrontendBg = TuiBgResponse;

    fn on_leave_active_slot(&mut self) {
        self.left_active_slot = true;
    }

    fn resolve_user_message(
        &mut self,
        text: String,
        mut images: Vec<ImageSource>,
    ) -> (String, Vec<ImageSource>) {
        let (text, resolved) =
            crate::state::images::resolve_image_tokens(self.pasted_images, &text);
        // The message carries the paths from here on: the files are the
        // session's now, and outlive this client (detach, resume, exit).
        let sent: Vec<std::path::PathBuf> = resolved
            .iter()
            .filter_map(|source| match source {
                ImageSource::Path(path) => Some(path.clone()),
                _ => None,
            })
            .collect();
        self.pasted_images.mark_sent(&sent);
        images.extend(resolved);
        (text, images)
    }

    fn reopen_model_picker_hint(&self) -> Option<String> {
        self.keymap.hint(crate::binding::Action::ModelPicker)
    }

    fn on_onboarding_started(&mut self) -> Vec<Action> {
        self.open_onboarding_picker = true;
        Vec::new()
    }

    fn on_history_prepended(&mut self, shift: usize, agent_replaces_dialog: bool) {
        if !agent_replaces_dialog {
            self.events.selection.rebase_lines(shift);
        }
    }

    fn on_sessions_changed(&mut self) {
        self.reindex_search = true;
    }

    fn on_file_index_ready(&mut self) {
        self.reindex_search = true;
    }

    fn on_copy_done(&mut self, auto: bool, chars: usize) {
        self.copy_done = Some((auto, chars));
    }

    fn run_bash_interactive(
        &mut self,
        command: &str,
        cwd: &Path,
    ) -> Option<(Option<i32>, Option<String>)> {
        let (mut shell_command, _) = crate::bash::interactive_command(command);
        let status =
            crate::terminal::run_suspended(self.mouse, || shell_command.current_dir(cwd).status());
        // Suspending deleted the kitty images and left the alternate
        // screen: every inline image is drawn again.
        self.graphics.screen_lost();
        let outcome = match status {
            Ok(Ok(s)) => {
                log::debug!("bash-mode interactive exited with code {:?}", s.code());
                (s.code(), None)
            }
            Ok(Err(e)) => {
                log::warn!("bash-mode interactive failed to execute: {e}");
                (Some(1), Some(e.to_string()))
            }
            Err(e) => {
                log::warn!("terminal error during interactive bash command: {e}");
                (Some(1), Some(e.to_string()))
            }
        };
        Some(outcome)
    }
}

fn with_hooks<R>(
    state: &mut AppState,
    f: impl FnOnce(&mut ClientState<TuiTranscriptRender, TuiRenderedDiff>, &mut TuiAppHooks<'_>) -> R,
) -> (R, Vec<Action>) {
    let mouse = state.core.config.ui.mouse;
    let mut hooks = TuiAppHooks {
        events: TuiEventHooks {
            focus: &mut state.focus,
            selection: &mut state.selection,
            attention: &mut state.attention,
        },
        keymap: &state.keymap,
        pasted_images: &mut state.pasted_images,
        graphics: &mut state.graphics,
        mouse,
        left_active_slot: false,
        open_onboarding_picker: false,
        reindex_search: false,
        copy_done: None,
    };
    let result = f(&mut state.core, &mut hooks);
    let left_active_slot = hooks.left_active_slot;
    let open_onboarding_picker = hooks.open_onboarding_picker;
    let reindex_search = hooks.reindex_search;
    let copy_done = hooks.copy_done;
    if left_active_slot {
        state.reset_tui_session_state();
    }
    if reindex_search {
        crate::keys_search::reindex(state);
    }
    if let Some((auto, chars)) = copy_done {
        state.on_copy_done(auto, chars);
    }
    let mut extra = Vec::new();
    if open_onboarding_picker {
        extra.extend(crate::keys_palette::open(
            state,
            crate::keys_palette::Opening::Login,
        ));
    }
    (result, extra)
}

fn with_hooks_actions(
    state: &mut AppState,
    f: impl FnOnce(
        &mut ClientState<TuiTranscriptRender, TuiRenderedDiff>,
        &mut TuiAppHooks<'_>,
    ) -> Vec<Action>,
) -> Vec<Action> {
    let (mut actions, extra) = with_hooks(state, f);
    actions.extend(extra);
    actions
}

pub(super) fn spawn_attach_request(
    state: &mut AppState,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse>,
    request: AttachRequest,
) {
    pled_harness_app::app::attach::spawn_attach_request(&mut state.core, client, bg_tx, request);
}

pub(super) fn dispatch_pending_attach_retry(
    state: &mut AppState,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse>,
) {
    pled_harness_app::app::attach::dispatch_pending_attach_retry(&mut state.core, client, bg_tx);
}

pub(super) fn queue_attach_overrides(state: &mut AppState, overrides: Vec<Request>) {
    pled_harness_app::app::attach::queue_attach_overrides(&mut state.core, overrides);
}

pub(super) fn snapshot_actions_after_apply(
    state: &mut AppState,
    had_pending_attach: bool,
    snapshot_landed: bool,
    snapshot_applied: bool,
) -> Vec<Action> {
    with_hooks_actions(state, |core, hooks| {
        pled_harness_app::app::attach::snapshot_actions_after_apply(
            core,
            had_pending_attach,
            snapshot_landed,
            snapshot_applied,
            hooks,
        )
    })
}

pub(super) fn dispatch_action(
    act: Action,
    state: &mut AppState,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse>,
) {
    let _ = with_hooks(state, |core, hooks| {
        pled_harness_app::app::dispatch::dispatch_action(act, core, client, bg_tx, hooks);
    });
}

pub(super) fn dispatch_global_refresh_action(
    act: Action,
    state: &mut AppState,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse>,
) {
    let _ = with_hooks(state, |core, hooks| {
        pled_harness_app::app::dispatch::dispatch_global_refresh_action(
            act, core, client, bg_tx, hooks,
        );
    });
}

pub(super) fn handle_bg_response(res: BgResponse, state: &mut AppState) -> Vec<Action> {
    if let BgResponse::Frontend(tui_bg) = res {
        match tui_bg {
            TuiBgResponse::InlineImage { key, decoded } => {
                if !state.inline_image_jobs.finish(&key) {
                    return Vec::new();
                }
                match &key.src {
                    // Both transcripts take a stored image: the frame pass of
                    // whichever shows it draws the cells.
                    crate::state::image_cache::ImageSrc::Stored(_) => {
                        state
                            .core
                            .session
                            .panel
                            .agent_transcript
                            .render
                            .images
                            .insert(key.clone(), decoded.clone());
                        state
                            .core
                            .session
                            .transcript
                            .render
                            .images
                            .insert(key, decoded);
                    }
                    crate::state::image_cache::ImageSrc::File(_) => {
                        state.image_strip.cells.insert(key, decoded);
                    }
                }
                state.dirty = true;
            }
            TuiBgResponse::ImageSizes { sizes } => {
                for (src, size) in sizes {
                    crate::state::images::image_size_ready(
                        &mut state.core.session.panel.agent_transcript,
                        &src,
                        size,
                    );
                    crate::state::images::image_size_ready(
                        &mut state.core.session.transcript,
                        &src,
                        size,
                    );
                }
                state.dirty = true;
            }
            TuiBgResponse::Graphic { key, result } => {
                state.graphics.finish(key, result);
                state.dirty = true;
            }
            TuiBgResponse::TaskOutput(landed) => super::task_tails::fold(state, *landed),
        }
        return Vec::new();
    }
    let actions = with_hooks_actions(state, |core, hooks| {
        pled_harness_app::app::handle_bg_response(res, core, hooks)
    });
    dedup_actions(actions)
}

pub(super) fn bound_paste(state: &mut AppState, text: String, now: Instant) -> String {
    pled_harness_app::app::prompt::bound_paste(&mut state.core, text, now)
}

pub(super) fn clear_list_loading(state: &mut AppState) {
    pled_harness_app::app::resync::clear_list_loading(&mut state.core);
}

pub(super) fn take_resync_action(state: &mut AppState, now: Instant) -> Option<Action> {
    pled_harness_app::app::resync::take_resync_action(&mut state.core, now)
}

pub(super) fn take_global_resync_actions(state: &mut AppState, requested: bool) -> Vec<Action> {
    pled_harness_app::app::resync::take_global_resync_actions(&mut state.core, requested)
}

#[cfg(test)]
pub(crate) fn handle_reply(
    res: Result<Reply, pled_harness_client::ClientError>,
    state: &mut AppState,
    context: Option<&SessionContext>,
) -> Vec<Action> {
    with_hooks_actions(state, |core, hooks| {
        pled_harness_app::app::reply::handle_reply(res, core, context, hooks)
    })
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn fold_attach_finished(
    state: &mut AppState,
    context: SessionContext,
    token: u64,
    request_client_context: ClientEventContext,
    client_context: ClientEventContext,
    attach: Attach,
    result: Result<pled_harness_types::SessionSnapshot, pled_harness_client::ClientError>,
) -> Vec<Action> {
    with_hooks_actions(state, |core, hooks| {
        pled_harness_app::app::attach::fold_attach_finished(
            core,
            context,
            token,
            request_client_context,
            client_context,
            attach,
            result,
            hooks,
        )
    })
}

#[cfg(test)]
pub(super) fn resolve_request(state: &mut AppState, request: Request) -> Request {
    let (resolved, _) = with_hooks(state, |_core, hooks| {
        pled_harness_app::app::prompt::resolve_request(request, hooks)
    });
    resolved
}

#[cfg(test)]
pub(super) fn defer_unbound_request(state: &mut AppState, req: Request) {
    let _ = with_hooks(state, |core, hooks| {
        pled_harness_app::app::dispatch::defer_unbound_request(core, req, hooks);
    });
}

#[cfg(test)]
pub(super) fn prompt_gate_open(state: &AppState) -> bool {
    pled_harness_app::app::prompt::prompt_gate_open(&state.core)
}

#[cfg(test)]
pub(super) fn queue_user_message_request(state: &mut AppState, request: Request) {
    pled_harness_app::app::prompt::queue_user_message_request(&mut state.core, request);
}

#[cfg(test)]
pub(super) fn queue_sequence(state: &mut AppState, requests: Vec<Request>, text: String) {
    pled_harness_app::app::prompt::queue_sequence(&mut state.core, requests, text);
}

#[cfg(test)]
pub(super) fn queue_pending_request(state: &mut AppState, request: Request) {
    pled_harness_app::app::dispatch::queue_pending_request(&mut state.core, request);
}
