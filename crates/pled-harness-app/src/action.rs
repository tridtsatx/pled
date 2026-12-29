//! Side effects requested by user interactions, slash commands and background
//! reply folding, independent of any frontend input or rendering framework.

use pled_harness_types::Request;

use crate::state::PromptBatch;

/// Side effects requested by a user action or folded reply.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Send(Request),
    /// Send a `Request::UserMessage` straight to the daemon even while a turn is active
    /// (picked up at the next step via `DeferredAdmission`).
    SendNow(Request),
    SendSequence {
        requests: Vec<Request>,
    },
    ContinuePromptBatch {
        id: u64,
    },
    SwitchSession {
        attach: pled_harness_types::Attach,
    },
    /// Ask the daemon for the panel's content (agent transcript or task output).
    LoadPanel,
    /// Ask for an older history page of the subagent shown in the panel.
    LoadAgentHistory,
    /// Ask for an older history page for the dialog.
    LoadHistory,
    /// Fetch the next page of agent cards for the rail.
    LoadAgents,
    /// Run bash command captured asynchronously.
    RunBashCaptured {
        command: String,
    },
}

/// Turn a [`PromptBatch`] into a single `Send` when it carries one request, or
/// a `SendSequence` when several requests must execute in order.
pub fn prompt_batch_action(batch: PromptBatch) -> Action {
    match batch.requests.as_slice() {
        [request] => Action::Send(request.clone()),
        _ => Action::SendSequence {
            requests: batch.requests,
        },
    }
}
