//! Pure decisions for the composer's footer action button and the Up-arrow
//! "edit last queued message" shortcut (no GPUI types, unit-tested).

/// What the single action button at the right end of the footer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterAction {
    /// Idle turn: `↵` icon button; `enabled` when there is text or an attachment.
    Send { enabled: bool },
    /// A turn is running and the draft is non-empty: `↵ Queue` button that queues
    /// the draft for delivery after the turn (same as pressing Enter).
    Queue,
    /// A turn is running and the draft is empty: square stop button.
    Stop,
}

/// Picks the footer action button from the turn state and whether the draft
/// (trimmed text or attachments) has something to send.
pub fn footer_action(busy: bool, can_send: bool) -> FooterAction {
    match (busy, can_send) {
        (true, true) => FooterAction::Queue,
        (true, false) => FooterAction::Stop,
        (false, enabled) => FooterAction::Send { enabled },
    }
}

/// Outcome of an unmodified Up arrow press in the composer (after the
/// completion popup had its chance to consume it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpArrowAction {
    /// Pull the most recently queued message back into the input for editing.
    RecallQueued,
    /// Let the text input handle Up (caret movement in a multi-line draft).
    PassThrough,
}

/// Up recalls the newest queued message only when the draft text is blank, so
/// Up keeps moving the caret inside a draft and never clobbers typed text.
pub fn up_arrow_action(plain_key: bool, draft_text: &str, queued_count: usize) -> UpArrowAction {
    if plain_key && queued_count > 0 && draft_text.trim().is_empty() {
        UpArrowAction::RecallQueued
    } else {
        UpArrowAction::PassThrough
    }
}

/// Merges a recalled queued message into the current draft: a blank draft is
/// replaced; otherwise the recalled text goes first, separated by a newline.
pub fn merge_recalled_text(recalled: &str, draft: &str) -> String {
    if draft.trim().is_empty() {
        recalled.to_owned()
    } else {
        format!("{recalled}\n{draft}")
    }
}

#[cfg(test)]
#[path = "action_state_tests.rs"]
mod action_state_tests;
