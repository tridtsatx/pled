//! The history as the provider has seen it.
//!
//! Between compactions the prompt must only grow: the provider caches the prefix it
//! was sent, and one changed byte rereads everything behind it at full price.
//! [`History`] therefore remembers how many messages the last request carried
//! (`wire_len`) and never rewrites those: a message that has to go away after it was
//! sent stays, and a marker at the end says so. Messages not yet sent can still be
//! removed outright — nothing caches them.

use std::collections::HashSet;

use pled_harness_types::{Message, MessageKind};
use std::sync::Arc;

use super::History;

/// Characters of a withdrawn message quoted in its marker.
const WITHDRAWN_QUOTE_CHARS: usize = 80;
/// Markers written for one withdrawal batch; the rest are counted in the last one.
const MAX_MARKERS: usize = 5;

impl History {
    /// The messages for a request, noting that the provider is about to see them
    /// all: from here on they are a cached prefix and are never rewritten.
    pub fn for_request(&mut self) -> Vec<Arc<Message>> {
        self.wire_len = self.messages.len();
        self.for_model()
    }

    /// The history was rewritten (compaction): the cached prefix is gone and the
    /// withdrawals it carried were folded into the summary.
    pub(crate) fn forget_wire(&mut self) {
        self.wire_len = 0;
        self.withdrawn.clear();
        self.rewritten = true;
    }

    /// Stamp or clear `meta.effort_before` on an unsent message (`index >= wire_len`).
    /// Returns `(seq, new_message)` when changed so the caller persists it.
    pub(crate) fn stamp_effort_before(
        &mut self,
        index: usize,
        update: Option<pled_harness_types::EffortUpdate>,
    ) -> Option<(u64, Arc<Message>)> {
        if index < self.wire_len {
            return None;
        }
        let existing = self.messages.get(index)?;
        if existing.meta.effort_before == update {
            return None;
        }
        let mut updated = (**existing).clone();
        updated.meta.effort_before = update;
        let arc = Arc::new(updated);
        self.messages[index] = arc.clone();
        let seq = *self.message_seqs.get(index)?;
        Some((seq, arc))
    }

    /// Remove `meta.effort_before` from every message in history (e.g. on model switch).
    pub(crate) fn clear_effort_markers(&mut self) {
        for msg in &mut self.messages {
            if msg.meta.effort_before.is_some() {
                let mut updated = (**msg).clone();
                updated.meta.effort_before = None;
                *msg = Arc::new(updated);
            }
        }
    }

    /// Take messages out of the model's view. `cancelled`: the user withdrew them.
    /// `deferred`: they belong to a turn that has not started (a queued message
    /// folded in early) and come back when it does. A message the provider has not
    /// seen is removed either way. One it has seen stays where it is — rewriting it
    /// would change the prefix of everything after — and a cancelled one is
    /// answered by a marker to append; a deferred one is left alone. Seqs already
    /// withdrawn are not marked twice.
    pub(crate) fn withdraw(
        &mut self,
        cancelled: &HashSet<u64>,
        deferred: &HashSet<u64>,
    ) -> Vec<Message> {
        let mut quotes = Vec::new();
        let mut index = 0;
        while index < self.message_seqs.len() {
            let seq = self.message_seqs[index];
            let is_cancelled = cancelled.contains(&seq);
            if !is_cancelled && !deferred.contains(&seq) {
                index += 1;
            } else if index >= self.wire_len {
                self.message_seqs.remove(index);
                self.messages.remove(index);
            } else {
                if is_cancelled && self.withdrawn.insert(seq) {
                    quotes.push(quote_of(&self.messages[index]));
                }
                index += 1;
            }
        }
        self.estimated_tokens = self
            .messages
            .iter()
            .map(|message| message.estimate_tokens())
            .sum();
        collapse(quotes)
    }
}

fn quote_of(message: &Message) -> String {
    let text = message.text();
    let quote: String = text.chars().take(WITHDRAWN_QUOTE_CHARS).collect();
    format!("- \"{}\"", quote.replace('\n', " "))
}

/// One reminder message for the whole batch (capped at [`MAX_MARKERS`] quotes).
fn collapse(quotes: Vec<String>) -> Vec<Message> {
    if quotes.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = quotes.iter().take(MAX_MARKERS).cloned().collect();
    if quotes.len() > MAX_MARKERS {
        lines.push(format!("- … and {} more", quotes.len() - MAX_MARKERS));
    }
    let text = format!(
        "<state_update>\nWithdrawn: the user cancelled these earlier messages; do not act on \
         them:\n{}\n</state_update>",
        lines.join("\n")
    );
    vec![
        Message::user(text)
            .with_kind(MessageKind::SystemReminder)
            .hidden(),
    ]
}
