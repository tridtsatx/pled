//! Attaching a session: the background attach request and its retry, the
//! session switch, folding the attach reply, and the flush of everything that
//! waited for a session (queued requests, `initial_prompt`, the post-attach
//! list batch).

use std::sync::{Arc, atomic::Ordering};
use std::time::Instant;

use pled_harness_client::{Client, ClientEventContext};
use pled_harness_i18n::t;
use pled_harness_types::state::ToastLevel;
use pled_harness_types::{Attach, Request};
use tokio::sync::mpsc;

#[cfg(test)]
#[path = "attach_tests.rs"]
mod attach_tests;

use super::OrchestrationHooks;
use super::bg_response::BgResponse;
use super::prompt::prompt_gate_open;
use crate::action::Action;
use crate::state::transcript::TranscriptRender;
use crate::state::{ClientState, EventHooks, SessionContext, is_no_model};

#[derive(Clone, Copy)]
pub enum AttachRequestKind {
    Attach,
    Switch,
    Retry,
}

pub struct AttachRequest {
    pub context: SessionContext,
    pub token: u64,
    pub request_client_context: ClientEventContext,
    pub attach: Attach,
    pub kind: AttachRequestKind,
    pub timing_started: Option<Instant>,
}

pub fn spawn_attach_request<T: TranscriptRender, D, F: Send + 'static>(
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    request: AttachRequest,
) {
    state.attach_in_flight = true;
    let cl = Arc::clone(client);
    let tx = bg_tx.clone();
    tokio::spawn(async move {
        let result = match request.kind {
            AttachRequestKind::Attach => cl.attach(request.attach.clone()).await,
            AttachRequestKind::Switch => cl.switch_session(request.attach.clone()).await,
            AttachRequestKind::Retry => cl.retry_attach(request.attach.clone()).await,
        };
        if let Some(started) = request.timing_started {
            crate::timing::mark(crate::timing::enabled(), "attach_snapshot", started);
        }
        let client_context = cl.event_context();
        let _ = tx.send(BgResponse::AttachFinished {
            context: request.context,
            token: request.token,
            request_client_context: request.request_client_context,
            client_context,
            attach: request.attach,
            result,
        });
    });
}

pub fn dispatch_pending_attach_retry<T: TranscriptRender, D, F: Send + 'static>(
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
) {
    let Some(pending) = state.take_pending_attach_retry() else {
        return;
    };
    spawn_attach_request(
        state,
        client,
        bg_tx,
        AttachRequest {
            context: pending.context,
            token: pending.token,
            request_client_context: client.event_context(),
            attach: pending.attach,
            kind: AttachRequestKind::Retry,
            timing_started: None,
        },
    );
}

/// `Action::SwitchSession`: leave the current session and attach the target.
pub fn switch_session<T: TranscriptRender, D, F: Send + 'static>(
    attach: Attach,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    hooks: &mut impl OrchestrationHooks,
) {
    if state.pending_attach.as_ref().is_some_and(|pending| {
        pending.attach == attach && (pending.retry_requested || state.attach_in_flight)
    }) {
        return;
    }
    if state.meta.is_some() {
        state.leave_session();
        hooks.on_leave_session();
    }
    if state
        .pending_attach
        .as_ref()
        .is_none_or(|pending| pending.attach != attach)
    {
        state.begin_attach(attach.clone());
    }
    if state.attach_in_flight {
        return;
    }
    let attach_client_context = client.event_context();
    // Both expects below are unreachable: `pending_attach` is `Some` here.
    // `leave_session` (the only call above that clears it) ran first, then
    // the block above either kept the pending attach for this same target or
    // `begin_attach` set a new one, and nothing between there and here takes it.
    let token = state
        .set_pending_attach_client_epoch(attach_client_context.session_epoch.wrapping_add(1))
        .expect("pending attach must exist");
    let attach_epoch = state
        .pending_attach_epoch_signal()
        .expect("pending attach epoch must exist");
    attach_epoch.store(
        attach_client_context.session_epoch.wrapping_add(1),
        Ordering::Release,
    );
    let context = state.session_context();
    spawn_attach_request(
        state,
        client,
        bg_tx,
        AttachRequest {
            context,
            token,
            request_client_context: attach_client_context,
            attach,
            kind: AttachRequestKind::Switch,
            timing_started: None,
        },
    );
}

/// `BgResponse::AttachFinished`: apply the snapshot of the attach still
/// pending, or retry / fail it.
#[allow(clippy::too_many_arguments)]
pub fn fold_attach_finished<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    context: SessionContext,
    token: u64,
    request_client_context: ClientEventContext,
    client_context: ClientEventContext,
    attach: Attach,
    result: Result<pled_harness_types::SessionSnapshot, pled_harness_client::ClientError>,
    hooks: &mut impl OrchestrationHooks,
) -> Vec<Action> {
    if request_client_context.connection_epoch > client_context.connection_epoch
        || request_client_context.session_epoch > client_context.session_epoch
    {
        return Vec::new();
    }
    if !state.context_is_current(&context)
        || state.pending_attach.as_ref().is_none_or(|pending| {
            pending.context != context || pending.attach != attach || pending.token != token
        })
    {
        return Vec::new();
    }
    match result {
        Ok(snapshot) => {
            let had_pending_attach = state.pending_attach.is_some();
            let snapshot_id = snapshot.meta.id.clone();
            let Some(actions) = apply_attach_snapshot(
                state,
                snapshot,
                &context,
                token,
                &client_context,
                &attach,
                hooks,
            ) else {
                return Vec::new();
            };
            state.attach_in_flight = false;
            log::info!(
                "client attached to session {}",
                state
                    .meta
                    .as_ref()
                    .map(|meta| meta.id.as_str())
                    .unwrap_or("")
            );
            state.finish_onboarding();
            state.config_check_want = true;
            if let Some(text) = state.take_branch_prefill_for(&snapshot_id) {
                hooks.on_prompt_inserted(text);
            }
            let mut ordered_actions = actions;
            ordered_actions.extend(flush_completed_attach(state, had_pending_attach, hooks));
            ordered_actions
        }
        Err(pled_harness_client::ClientError::Timeout(err)) => {
            state.attach_in_flight = false;
            if state.request_attach_retry() {
                log::warn!("session attach timed out; retrying the pending attempt: {err}");
                Vec::new()
            } else {
                log::error!("session attach retry limit reached: {err}");
                state.fail_pending_attach();
                state.push_notice_with_level(
                    ToastLevel::Error,
                    t!(
                        "app-attach-failed",
                        reason = pled_harness_client::ClientError::Timeout(err).to_string()
                    ),
                );
                Vec::new()
            }
        }
        Err(err) => {
            state.attach_in_flight = false;
            if attach_error_is_transient(&err) {
                log::warn!("session attach will retry after reconnect: {err}");
                return Vec::new();
            }
            if matches!(
                &attach,
                Attach::Resume { session }
                    if state
                        .pending_branch_prefill
                        .as_ref()
                        .is_some_and(|p| p.session.as_ref() == Some(session))
            ) {
                state.clear_pending_branch_prefill();
            }
            // No model yet (a first run): onboarding, not an exit.
            if is_no_model(&err) {
                log::info!("session attach needs a model; onboarding");
                let hint = hooks.reopen_model_picker_hint();
                state.begin_onboarding(attach, hint.as_deref());
                return hooks.on_onboarding_started();
            }
            // The session is gone (deleted, or never persisted): open a new one
            // instead of showing an error.
            if let pled_harness_client::ClientError::Daemon(message) = &err
                && let Some(fallback) = state.missing_session_fallback(&attach, message)
            {
                log::warn!("attached session no longer exists; opening a new one: {message}");
                state.fail_pending_attach();
                state.notify_missing_session();
                return vec![Action::SwitchSession { attach: fallback }];
            }
            let reason = err.to_string();
            log::error!("session attach failed: {err}");
            // The onboarding attach failed for another reason: the picker is
            // still the way on, so the client stays up.
            if state.onboarding.is_some() {
                state.drop_pending_attach();
                state.discard_queued_fusion();
                state.push_notice_with_level(
                    ToastLevel::Error,
                    t!("app-attach-failed", reason = &reason),
                );
                return Vec::new();
            }
            state.fail_pending_attach();
            state.push_notice_with_level(
                ToastLevel::Error,
                t!("app-attach-failed", reason = &reason),
            );
            Vec::new()
        }
    }
}

fn attach_error_is_transient(error: &pled_harness_client::ClientError) -> bool {
    matches!(error, pled_harness_client::ClientError::Disconnected)
}

/// Apply a current attach snapshot and flush requests queued while no session existed.
fn apply_attach_snapshot<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    snapshot: pled_harness_types::SessionSnapshot,
    context: &SessionContext,
    token: u64,
    client_context: &ClientEventContext,
    attach: &Attach,
    hooks: &mut impl EventHooks,
) -> Option<Vec<Action>> {
    if !state.accepts_attach_with_token(context, token, client_context, attach, &snapshot) {
        return None;
    }
    state.pending_attach = None;
    state.accept_attach_context(client_context);
    Some(apply_snapshot_and_actions(state, snapshot, hooks))
}

pub fn apply_scoped_snapshot<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    snapshot: pled_harness_types::SessionSnapshot,
    context: &SessionContext,
    hooks: &mut impl EventHooks,
) -> Vec<Action> {
    if !state.context_is_current(context)
        || state
            .meta
            .as_ref()
            .is_some_and(|meta| meta.id != snapshot.meta.id)
    {
        return Vec::new();
    }
    apply_snapshot_and_actions(state, snapshot, hooks)
}

fn apply_snapshot_and_actions<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    snapshot: pled_harness_types::SessionSnapshot,
    hooks: &mut impl EventHooks,
) -> Vec<Action> {
    let applied = state.apply_snapshot_with(snapshot, Instant::now(), hooks);
    snapshot_actions_after_apply(state, false, true, applied, hooks)
}

/// Startup overrides ride the pending-request queue, which the first attach
/// flushes before `initial_prompt`, so the prompt already runs on them.
pub fn queue_attach_overrides<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    overrides: Vec<Request>,
) {
    for request in overrides {
        super::dispatch::queue_pending_request(state, request);
    }
}

fn post_attach_actions<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    hooks: &impl EventHooks,
) -> Vec<Action> {
    // First, so the turn the startup prompt starts streams only what is drawn. The
    // client replays it after a reconnect; panel loads update it.
    let mut actions = vec![Action::Send(super::panel::interest_request(
        state
            .panel_agent_target_with(hooks.focused_panel_target())
            .as_ref(),
    ))];
    if prompt_gate_open(state)
        && let Some(prompt) = state.initial_prompt.take()
    {
        actions.push(Action::Send(Request::UserMessage {
            text: prompt,
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        }));
    }
    // The session's project decides which templates and skills `/` offers.
    crate::commands::templates::reload(&state.paths, &state.cwd());
    actions.extend([
        Action::Send(Request::ListPlugins),
        Action::Send(Request::ListSkills),
        Action::Send(Request::ListMcpServers),
        Action::Send(Request::ListSessions {
            limit: 50,
            cwd: None,
            before: None,
        }),
        Action::Send(Request::ListModels),
        // Which providers are usable decides which model rows the picker shows;
        // asked up front (and cached on disk) so it does not fill in late.
        Action::Send(Request::ListAuth),
        Action::Send(Request::UpdateStatus),
    ]);
    // No `BrowseMarketplace` here: the catalogue is a network fetch (a GitHub raw file by
    // default), so it waits for the view that shows it (the plugins menu refreshes it when
    // opened); the disk cache already fills what the views show before that.
    actions
}

fn flush_completed_attach<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    had_pending_attach: bool,
    hooks: &impl EventHooks,
) -> Vec<Action> {
    if !had_pending_attach || state.pending_attach.is_some() {
        return Vec::new();
    }
    let mut actions: Vec<Action> = state.pending_requests.drain(..).map(Action::Send).collect();
    actions.extend(post_attach_actions(state, hooks));
    actions
}

pub fn snapshot_actions_after_apply<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    had_pending_attach: bool,
    snapshot_landed: bool,
    snapshot_applied: bool,
    hooks: &impl EventHooks,
) -> Vec<Action> {
    if !snapshot_landed || !snapshot_applied {
        return Vec::new();
    }
    let mut actions = if had_pending_attach && state.pending_attach.is_none() {
        flush_completed_attach(state, true, hooks)
    } else {
        state.pending_requests.drain(..).map(Action::Send).collect()
    };
    if state.rail.needs_live_agents() {
        actions.push(Action::LoadAgents);
    }
    actions
}
