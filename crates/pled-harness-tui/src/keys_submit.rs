//! What Enter does with the draft: send it, queue it behind a running turn,
//! or run it as the client's own `/command` or `!cmd`.

use std::time::Instant;

use pled_harness_i18n::t;

use pled_harness_types::Request;

use crate::commands;
use crate::keys::Action;
use crate::state::AppState;

pub(crate) use pled_harness_app::action::prompt_batch_action;

#[cfg(test)]
#[path = "keys_submit_tests.rs"]
mod keys_submit_tests;

pub(crate) fn queue_prompt(state: &mut AppState, now: Instant) -> Vec<Action> {
    if state.input.queue_is_full() {
        state.push_toast(
            pled_harness_types::ToastLevel::Warn,
            t!("app-prompt-queue-full-title"),
            Some(t!(
                "app-prompt-queue-full-detail",
                max = crate::state::input::PROMPT_QUEUE_CAP
            )),
            now,
        );
        return vec![];
    }
    let Some(text) = state.take_prompt(now) else {
        return vec![];
    };
    state.pasted_images.mark_submitted(&text);
    state.input.queue_push(text);
    vec![]
}

pub(crate) fn submit_prompt(state: &mut AppState, now: Instant) -> Vec<Action> {
    if state.turn_boundary_pending || state.user_msgs_in_flight > 0 {
        if state.input.is_empty() {
            return vec![];
        }
        return queue_prompt(state, now);
    }
    if state.input.is_empty() {
        return state
            .take_retry_batch()
            .map(prompt_batch_action)
            .into_iter()
            .collect();
    }
    let Some(text) = state.take_prompt(now) else {
        return vec![];
    };
    state.pasted_images.mark_submitted(&text);
    if text.starts_with('/') || text.starts_with('!') {
        return dispatch_command(state, &text);
    }
    vec![Action::Send(Request::UserMessage {
        text,
        images: Vec::new(),
        message_id: None,
        attachments: Vec::new(),
    })]
}

/// A known `/command` or a `!cmd` is the client's, not the model's: it runs
/// the moment it is entered, turn or no turn, and never waits in the prompt
/// queue to go out as text (audit #2). `None` for anything else — a plain
/// prompt, or a `/path` that names no command, which queues as written.
pub(crate) fn run_command_now(state: &mut AppState, now: Instant) -> Option<Vec<Action>> {
    let text = &state.input.text;
    let command = match text.strip_prefix('/') {
        Some(rest) => {
            let name = rest.split_whitespace().next().unwrap_or("");
            commands::find_command(name).is_some()
        }
        None => text.starts_with('!'),
    };
    if !command {
        return None;
    }
    let Some(text) = state.take_prompt(now) else {
        return Some(vec![]);
    };
    state.pasted_images.mark_submitted(&text);
    Some(dispatch_command(state, &text))
}

/// Run `/command …` or `!cmd` (the caller checked the prefix).
fn dispatch_command(state: &mut AppState, text: &str) -> Vec<Action> {
    let Some(rest) = text.strip_prefix('!') else {
        return commands::execute(state, text);
    };
    let cmd = rest.trim().to_string();
    if cmd.is_empty() {
        return vec![];
    }
    crate::bash::record_history(&mut state.input.bash_history, &cmd);
    if crate::bash::is_interactive(&cmd) {
        return vec![Action::RunBashInteractive { command: cmd }];
    }
    vec![Action::RunBashCaptured { command: cmd }]
}
