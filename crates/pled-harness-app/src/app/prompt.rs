//! Sending prompts: the prompt gate, the prompt queue and pending batches,
//! `[Image N]` token resolution, the detach-then-send batch steps, and
//! folding the user-message replies.

use std::sync::Arc;
use std::time::Instant;

use pled_harness_client::{Client, ClientEventContext};
use pled_harness_i18n::t;
use pled_harness_types::state::ToastLevel;
use pled_harness_types::{Reply, Request};
use tokio::sync::mpsc;

use super::OrchestrationHooks;
use super::bg_response::BgResponse;
use super::reply::{ReplyScope, handle_reply, reply_scope_is_current, session_reply_is_current};
use crate::action::Action;
use crate::state::transcript::TranscriptRender;
use crate::state::{ClientState, PromptBatch, RequestBarrier, UserMessageInFlight};

#[cfg(test)]
#[path = "barriers_tests.rs"]
mod barriers_tests;

pub fn prompt_gate_open<T: TranscriptRender, D>(state: &ClientState<T, D>) -> bool {
    state.meta.is_some()
        && matches!(state.connection, crate::state::Connection::Connected)
        && !state.awaiting_snapshot
        && !state.resync_want
        && !state.turn_active
        && state.user_msgs_in_flight == 0
        && !state.turn_boundary_pending
        && !state.prompt_path_held()
}

/// A terminal hands over a bracketed paste of any size in one event, and every
/// step downstream — the prompt's normalize pass, the chip store — walks the
/// whole payload. Cut it at the prompt's own cap (`PROMPT_MAX_BYTES`) here, so
/// the loop never touches more than the cap and the loss is reported instead
/// of silent.
pub fn bound_paste<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    text: String,
    now: Instant,
) -> String {
    let cap = pled_harness_types::PROMPT_MAX_BYTES;
    let received = text.len();
    let (text, truncated) = crate::state::pasted_text::cut_at_bytes(text, cap);
    if truncated {
        log::warn!("pasted text truncated to {cap} bytes ({received} bytes)");
        state.push_toast(
            ToastLevel::Warn,
            t!("app-prompt-paste-truncated-title", cap = cap),
            Some(t!("app-prompt-paste-truncated-detail", bytes = received)),
            now,
        );
    }
    text
}

pub fn resolve_request(request: Request, hooks: &mut impl OrchestrationHooks) -> Request {
    match request {
        Request::UserMessage {
            text,
            images,
            message_id,
            attachments,
        } => {
            let (text, images) = hooks.resolve_user_message(text, images);
            Request::UserMessage {
                text,
                images,
                message_id,
                attachments,
            }
        }
        other => other,
    }
}

pub fn queue_user_message_request<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    request: Request,
) {
    let Request::UserMessage { text, .. } = request else {
        return;
    };
    if state.input.queue_push(text.clone()) {
        state.dirty = true;
        return;
    }
    state.input.restore_text(text);
    state.push_toast(
        ToastLevel::Warn,
        t!("app-prompt-queue-full-title"),
        Some(t!(
            "app-prompt-queue-full-detail",
            max = crate::state::input::PROMPT_QUEUE_CAP
        )),
        Instant::now(),
    );
}

pub fn queue_sequence<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    requests: Vec<Request>,
    text: String,
) {
    if state.session.queue_sequence(PromptBatch { requests }) {
        state.dirty = true;
        return;
    }
    state.input.restore_text(text);
    state.push_toast(
        ToastLevel::Warn,
        t!("app-prompt-queue-full-title"),
        Some(t!(
            "app-prompt-queue-full-detail",
            max = crate::state::input::PROMPT_QUEUE_CAP
        )),
        Instant::now(),
    );
}

/// Session requests that depend on each other — a route switch, then the
/// effort or ZDR it enables. One task sends them in order and stops at the
/// first refusal, whose error lands like any reply's. Without a session the
/// run waits whole in the sequence queue, so it keeps its order. In flight it
/// holds the prompt path (`RequestBarrier::Settings`) until its reply, so a
/// prompt sent after it runs on the settings it asked for.
fn send_ordered<T: TranscriptRender, D, F: Send + 'static>(
    requests: Vec<Request>,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    hooks: &mut impl OrchestrationHooks,
) {
    let client_context = client.event_context();
    if state.meta.is_none() || state.awaiting_snapshot || client_context.session.is_none() {
        if !state.session.queue_sequence(PromptBatch { requests }) {
            state.push_notice_with_level(ToastLevel::Warn, t!("app-prompt-request-queue-full"));
        }
        return;
    }
    let requests: Vec<Request> = requests
        .into_iter()
        .map(|request| resolve_request(request, hooks))
        .collect();
    let scope = ReplyScope::Session {
        context: state.session_context(),
        client_context: client_context.clone(),
    };
    state.raise_barrier(RequestBarrier::Settings);
    let cl = Arc::clone(client);
    let tx = bg_tx.clone();
    tokio::spawn(async move {
        let res = cl
            .request_sequence(client_context, requests)
            .await
            .map(|mut replies| replies.pop().unwrap_or(Reply::Ok));
        let _ = tx.send(BgResponse::BarrierReply {
            barrier: RequestBarrier::Settings,
            scope,
            res,
        });
    });
}

/// `BgResponse::BarrierReply`: release the prompt path, then fold the reply
/// like any other; the loop drains what waited behind it. The release only
/// asks that the barrier is this reply's (`owns_barrier_reply`), not that the
/// session is snapshot-current: a reply landing while a snapshot is awaited
/// must still let go. A clear the daemon carried out takes the queued prompts
/// with it, whichever of this reply and `ContextCleared` lands first.
pub fn fold_barrier_reply<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    barrier: RequestBarrier,
    scope: ReplyScope,
    res: Result<Reply, pled_harness_client::ClientError>,
    hooks: &mut impl OrchestrationHooks,
) -> Vec<Action> {
    let (generation, deferred_epoch, slot) = match &scope {
        ReplyScope::Session { context, .. } => {
            (context.generation, context.deferred_epoch, context.slot)
        }
        ReplyScope::Global { context } | ReplyScope::Ui { context } => {
            (context.generation, context.deferred_epoch, context.slot)
        }
    };
    let owned = state.owns_barrier_reply(generation, deferred_epoch, slot);
    // Still holding: `ContextCleared` has not dropped the queue yet, so the
    // prompts in it now were queued before the clear.
    let clear_pending = owned && barrier == RequestBarrier::Clear && state.clear_in_flight;
    if owned {
        state.lower_barrier(barrier);
    }
    if !reply_scope_is_current(state, &scope) {
        return Vec::new();
    }
    if clear_pending && matches!(res, Ok(Reply::Ok)) {
        state.drop_prompts_of_cleared_context(Instant::now());
    }
    let context = match &scope {
        ReplyScope::Session { context, .. } => Some(context),
        ReplyScope::Global { .. } | ReplyScope::Ui { .. } => None,
    };
    handle_reply(res, state, context, hooks)
}

fn fail_prompt_batch<T: TranscriptRender, D>(state: &mut ClientState<T, D>, id: u64) {
    if state.session.finish_user_message(id, true).is_none() {
        return;
    }
    state.push_toast(
        ToastLevel::Warn,
        t!("app-prompt-not-sent-title"),
        Some(t!("app-prompt-not-sent-detail")),
        Instant::now(),
    );
}

fn spawn_prompt_batch_step<F: Send + 'static>(
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    ticket: UserMessageInFlight,
    request: Request,
    client_context: ClientEventContext,
) {
    let cl = Arc::clone(client);
    let tx = bg_tx.clone();
    tokio::spawn(async move {
        let result = cl
            .request_sequence(client_context.clone(), [request.clone()])
            .await
            .and_then(|mut replies| {
                replies
                    .pop()
                    .ok_or(pled_harness_client::ClientError::UnexpectedReply {
                        request: request.name().to_string(),
                        reply: "empty sequence reply".into(),
                    })
            });
        let _ = tx.send(BgResponse::UserMessageStepDone {
            ticket,
            client_context,
            request,
            result,
        });
    });
}

/// `Action::SendSequence`: a detach-then-send batch, queued while the
/// prompt gate is closed — or an ordered run of settings ([`send_ordered`]).
pub fn send_sequence<T: TranscriptRender, D, F: Send + 'static>(
    requests: Vec<Request>,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    hooks: &mut impl OrchestrationHooks,
) {
    let user_text = match requests.as_slice() {
        [Request::DetachTurn, Request::UserMessage { text, .. }] => text.clone(),
        _ => return send_ordered(requests, state, client, bg_tx, hooks),
    };
    if state.meta.is_none()
        || !matches!(state.connection, crate::state::Connection::Connected)
        || state.awaiting_snapshot
        || state.resync_want
        || state.user_msgs_in_flight > 0
        || state.turn_boundary_pending
        || state.initial_prompt.is_some()
        || state.has_retry_request()
        || state.prompt_path_held()
    {
        queue_sequence(state, requests, user_text);
        return;
    }
    let client_context = client.event_context();
    if client_context.session.is_none() {
        queue_sequence(state, requests, user_text);
        return;
    }
    let requests = requests
        .into_iter()
        .map(|request| resolve_request(request, hooks))
        .collect::<Vec<_>>();
    let context = state.session_context();
    let Some(ticket) = state
        .session
        .begin_user_message_sequence(context, PromptBatch { requests })
    else {
        state.input.restore_text(user_text);
        return;
    };
    let Some(request) = ticket.sequence.requests.first().cloned() else {
        fail_prompt_batch(state, ticket.id);
        return;
    };
    spawn_prompt_batch_step(client, bg_tx, ticket, request, client_context);
}

/// `Action::ContinuePromptBatch`: send the next step of a batch in flight.
pub fn continue_prompt_batch<T: TranscriptRender, D, F: Send + 'static>(
    id: u64,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
) {
    let Some(ticket) = state.session.user_message_ticket(id) else {
        return;
    };
    if state.meta.is_none()
        || !matches!(state.connection, crate::state::Connection::Connected)
        || state.awaiting_snapshot
        || state.resync_want
    {
        fail_prompt_batch(state, id);
        return;
    }
    let client_context = client.event_context();
    if client_context.session.is_none() {
        fail_prompt_batch(state, id);
        return;
    }
    let Some(request) = ticket.sequence.requests.first().cloned() else {
        fail_prompt_batch(state, id);
        return;
    };
    spawn_prompt_batch_step(client, bg_tx, ticket, request, client_context);
}

/// `BgResponse::UserMessageDone`.
pub fn fold_user_message_done<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    ticket: UserMessageInFlight,
    client_context: ClientEventContext,
    result: Result<Reply, pled_harness_client::ClientError>,
    hooks: &mut impl OrchestrationHooks,
) -> Vec<Action> {
    if !session_reply_is_current(state, &ticket.context, &client_context) {
        return Vec::new();
    }
    let failed = !matches!(&result, Ok(Reply::Ok));
    if state
        .session
        .finish_user_message(ticket.id, failed)
        .is_none()
    {
        return Vec::new();
    }
    let mut actions = handle_reply(result, state, Some(&ticket.context), hooks);
    if failed {
        state.push_toast(
            ToastLevel::Warn,
            t!("app-prompt-not-sent-title"),
            Some(t!("app-prompt-not-sent-detail")),
            Instant::now(),
        );
    }
    if !failed
        && !state.turn_boundary_pending
        && let Some(req) = state.drain_prompt_queue()
    {
        actions.push(Action::Send(req));
    }
    actions
}

/// `BgResponse::UserMessageStepDone`.
pub fn fold_user_message_step_done<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    ticket: UserMessageInFlight,
    client_context: ClientEventContext,
    request: Request,
    result: Result<Reply, pled_harness_client::ClientError>,
    hooks: &mut impl OrchestrationHooks,
) -> Vec<Action> {
    if !session_reply_is_current(state, &ticket.context, &client_context) {
        return Vec::new();
    }
    let succeeded = matches!(
        (&request, &result),
        (Request::DetachTurn, Ok(Reply::TurnDetached { .. }))
            | (Request::UserMessage { .. }, Ok(Reply::Ok))
    );
    if succeeded {
        let Some(remaining) = state
            .session
            .complete_user_message_step(ticket.id, &request)
        else {
            return Vec::new();
        };
        if !remaining.requests.is_empty() {
            return vec![Action::ContinuePromptBatch { id: ticket.id }];
        }
        if state
            .session
            .finish_user_message(ticket.id, false)
            .is_none()
        {
            return Vec::new();
        }
        let mut actions = handle_reply(result, state, Some(&ticket.context), hooks);
        if !state.turn_boundary_pending
            && let Some(req) = state.drain_prompt_queue()
        {
            actions.push(Action::Send(req));
        }
        return actions;
    }
    if state.session.finish_user_message(ticket.id, true).is_none() {
        return Vec::new();
    }
    let actions = match result {
        Ok(reply) => handle_reply(
            Err(pled_harness_client::ClientError::UnexpectedReply {
                request: request.name().into(),
                reply: format!("{reply:?}"),
            }),
            state,
            Some(&ticket.context),
            hooks,
        ),
        Err(err) => handle_reply(Err(err), state, Some(&ticket.context), hooks),
    };
    state.push_toast(
        ToastLevel::Warn,
        t!("app-prompt-not-sent-title"),
        Some(t!("app-prompt-not-sent-detail")),
        Instant::now(),
    );
    actions
}
