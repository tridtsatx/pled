//! Action dispatch: every `Action` the loop receives ends here — local
//! work runs inline, daemon requests are spawned with their reply routed back
//! through `BgResponse`, and requests that cannot fly yet wait in
//! `state.pending_requests`.

use std::sync::Arc;
use std::time::Instant;

use pled_harness_client::Client;
use pled_harness_types::Request;
use tokio::sync::mpsc;

use super::OrchestrationHooks;
use super::attach::switch_session;
use super::bg_response::BgResponse;
use super::panel::{load_agents, load_history, load_older_agent_history, load_panel};
use super::prompt::{continue_prompt_batch, queue_user_message_request, send_sequence};
use super::reply::{send_request, send_request_now};
use crate::action::Action;
use crate::state::ClientState;
use crate::state::transcript::TranscriptRender;

/// Cap on session-bound requests queued while the attach is in flight —
/// past it the oldest is dropped; a user cannot out-type a snapshot.
const PENDING_REQUESTS_CAP: usize = 16;

pub fn dispatch_action<T: TranscriptRender, D, F: Send + 'static>(
    act: Action,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    hooks: &mut impl OrchestrationHooks,
) {
    dispatch_action_inner(act, state, client, bg_tx, false, hooks);
}

pub fn dispatch_global_refresh_action<T: TranscriptRender, D, F: Send + 'static>(
    act: Action,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    hooks: &mut impl OrchestrationHooks,
) {
    dispatch_action_inner(act, state, client, bg_tx, true, hooks);
}

fn dispatch_action_inner<T: TranscriptRender, D, F: Send + 'static>(
    act: Action,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    global_refresh: bool,
    hooks: &mut impl OrchestrationHooks,
) {
    match act {
        Action::SwitchSession { attach } => switch_session(attach, state, client, bg_tx, hooks),
        Action::SendSequence { requests } => send_sequence(requests, state, client, bg_tx, hooks),
        Action::ContinuePromptBatch { id } => continue_prompt_batch(id, state, client, bg_tx),
        Action::Send(req) => send_request(req, state, client, bg_tx, global_refresh, hooks),
        Action::SendNow(req) => send_request_now(req, state, client, bg_tx, hooks),
        Action::RunBashCaptured { command } => {
            if state.awaiting_snapshot {
                return;
            }
            log::info!("bash-mode captured start: {command}");
            let context = state.session_context();
            let client_context = client.event_context();
            let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
            let run_id = state.start_bash_run(cancel_tx);
            let tx = bg_tx.clone();
            let cwd = state.cwd();
            let bash_env = crate::bash::BashEnv {
                exe: client.exe_path(),
                socket: client.socket_path().map(std::path::Path::to_path_buf),
                session: client_context.session.clone(),
            };
            tokio::spawn(async move {
                let result =
                    crate::bash::run_captured_with_env(&command, &cwd, &bash_env, cancel_rx).await;
                let _ = tx.send(BgResponse::BashCompleted {
                    run_id,
                    context,
                    client_context,
                    result,
                });
            });
        }
        Action::LoadPanel => load_panel(state, client, bg_tx),
        Action::LoadAgentHistory => load_older_agent_history(state, client, bg_tx),
        Action::LoadHistory => load_history(state, client, bg_tx),
        Action::LoadAgents => load_agents(state, client, bg_tx),
    }
}

pub fn queue_pending_request<T: TranscriptRender, D>(state: &mut ClientState<T, D>, req: Request) {
    if state.pending_requests.contains(&req) {
        log::debug!("pending request already queued: {}", req.name());
        return;
    }
    if state.pending_requests.len() >= PENDING_REQUESTS_CAP {
        let dropped = state.pending_requests.pop_front();
        log::warn!(
            "pending request queue full ({PENDING_REQUESTS_CAP}); dropped oldest: {dropped:?}"
        );
    }
    state.pending_requests.push_back(req);
}

/// A request the daemon cannot serve yet: the client holds no session for it,
/// so it waits for the next attach instead of vanishing. Losing it silently
/// strands whatever the user is blocked on — a permission reply, a question
/// answer, a cron edit.
pub fn defer_unbound_request<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    req: Request,
    hooks: &mut impl OrchestrationHooks,
) {
    let is_user_message = matches!(&req, Request::UserMessage { .. });
    let is_resync = matches!(&req, Request::GetSnapshot);
    if is_user_message {
        queue_user_message_request(state, req, hooks);
    } else if is_resync {
        state.release_resync_barrier_with(false, Instant::now(), hooks);
    } else {
        queue_pending_request(state, req);
    }
}
