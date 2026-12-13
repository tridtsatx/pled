//! The output of finished background tasks, read for their transcript cards.
//!
//! The draw path books the tasks whose card is on screen (`Transcript::want_task_tails`);
//! `dispatch` sends the `GetTaskOutput` for each booking off the frame path, and `fold` files
//! the answer, which redraws the cards (`Transcript::apply_task_tail`). The cache and its
//! caps live in `pled_harness_app::state::task_output`.

use std::sync::Arc;

use pled_harness_app::app::reply::deferred_reply_is_current;
use pled_harness_app::state::task_output::{TAIL_LINES, TaskOutputTail};
use pled_harness_client::{Client, ClientError, ClientEventContext};
use pled_harness_types::{Reply, Request, TaskId};
use tokio::sync::mpsc;

use super::hooks::{BgResponse, TuiBgResponse};
use crate::state::{AppState, SessionContext};

/// The `GetTaskOutput` reads the last frame booked.
pub(super) fn dispatch(
    state: &mut AppState,
    bg_tx: &mpsc::UnboundedSender<BgResponse>,
    client: &Arc<Client>,
) {
    for task in state.transcript.task_tails.take_requests() {
        let client_context = client.event_context();
        if client_context.session.is_none() {
            // Not attached to a session: nobody to ask. The next frame books it again.
            state.transcript.task_tails.cancel(&task);
            continue;
        }
        let context = state.session_context();
        let client = Arc::clone(client);
        let tx = bg_tx.clone();
        tokio::spawn(async move {
            let result = client
                .request_session_for(
                    client_context.clone(),
                    Request::GetTaskOutput {
                        task: task.clone(),
                        // One line more than the card shows says whether there was more.
                        tail_lines: TAIL_LINES as u32 + 1,
                    },
                )
                .await;
            let _ = tx.send(BgResponse::Frontend(TuiBgResponse::TaskOutput(Box::new(
                Landed {
                    context,
                    client_context,
                    task,
                    result,
                },
            ))));
        });
    }
}

/// The daemon's answer to one read.
pub(super) struct Landed {
    pub context: SessionContext,
    pub client_context: ClientEventContext,
    pub task: TaskId,
    pub result: Result<Reply, ClientError>,
}

/// A read landed. Whatever the daemon answered, the card is settled: an error leaves it
/// without output rather than asking again on every frame.
pub(super) fn fold(state: &mut AppState, landed: Landed) {
    let Landed {
        context,
        client_context,
        task,
        result,
    } = landed;
    if !deferred_reply_is_current(&state.core, &context, &client_context) {
        state.transcript.task_tails.cancel(&task);
        return;
    }
    let tail = match result {
        Ok(Reply::TaskOutput { lines, .. }) => Some(TaskOutputTail::from_lines(&lines)),
        Ok(_) | Err(_) => None,
    };
    state.transcript.apply_task_tail(&task, tail);
    state.dirty = true;
}

#[cfg(test)]
#[path = "task_tails_tests.rs"]
mod task_tails_tests;
