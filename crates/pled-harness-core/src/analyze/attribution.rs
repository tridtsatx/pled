//! Splitting one provider request into categories.
//!
//! The provider reports a single `input_tokens` number for the whole prompt and
//! nothing finer. The split below is therefore built from the same pieces the
//! request was assembled from, each run through Pled Harness's chars/4 estimator —
//! the identical estimator the context window and `/compact` budget already
//! use, so the page cannot disagree with the thing it is measuring. Only
//! `reply` is a real count: it is the provider's own `output_tokens`.

use std::sync::Arc;

use pled_harness_types::{
    CategoryTotals, ContentBlock, Message, Role, ToolDefinition, Usage, estimate_tokens_for_chars,
};

/// What one request cost, split by category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequestAttribution {
    pub categories: CategoryTotals,
    /// Provider-reported input for the request; 0 when it reported none.
    pub reported_input: u64,
    /// Provider-reported output, including reasoning, just like `categories.reply`.
    pub reported_output: u64,
    pub cache_read: u64,
}

impl RequestAttribution {
    /// Attribute one assembled `CompletionRequest`.
    ///
    /// `history` must be the same slice the request carried — `Agent::history`
    /// is *not* it, since `for_model()` is what filters it. Passing a superset
    /// would bill the model for messages it was never sent.
    ///
    /// `reply` takes `output_tokens` as reported, without adding reasoning twice.
    ///
    /// The split itself needs nothing but the request, so it can be taken
    /// *before* the call — which is the only place the caller's copy of the
    /// history still exists. The reported counts are then attached by
    /// [`Self::with_usage`], because they are only known once the model has
    /// answered and the request has been consumed.
    pub fn from_request(
        system_static: &str,
        system_dynamic: &str,
        tools: &[ToolDefinition],
        history: &[Arc<Message>],
    ) -> Self {
        Self::from_counts(
            system_static,
            system_dynamic,
            tools,
            HistoryChars::count(history),
        )
    }

    pub(crate) fn from_counts(
        system_static: &str,
        system_dynamic: &str,
        tools: &[ToolDefinition],
        counts: HistoryChars,
    ) -> Self {
        let categories = CategoryTotals {
            instructions: chars(system_static) + chars(system_dynamic),
            tool_defs: tools
                .iter()
                .map(|tool| u64::from(tool.estimate_tokens()))
                .fold(0, u64::saturating_add),
            history: estimate(counts.conversation),
            tool_results: estimate(counts.results),
            reply: 0,
        };
        Self {
            categories,
            reported_input: 0,
            reported_output: 0,
            cache_read: 0,
        }
    }

    /// Attach what the provider reported. The reply is the whole output, reasoning
    /// included (`Usage::output_tokens` already counts it).
    pub fn with_usage(mut self, usage: &Usage) -> Self {
        self.categories.reply = usage.output_tokens;
        self.reported_input = usage.input_tokens;
        self.reported_output = usage.output_tokens;
        self.cache_read = usage.cache_read_tokens;
        self
    }
}

/// Kept for a caller that has both halves at once — a test, or a provider that
/// reports usage before the request is dropped.
impl RequestAttribution {
    #[allow(dead_code)]
    pub fn from_request_with_usage(
        system_static: &str,
        system_dynamic: &str,
        tools: &[ToolDefinition],
        history: &[Arc<Message>],
        usage: &Usage,
    ) -> Self {
        Self::from_request(system_static, system_dynamic, tools, history).with_usage(usage)
    }
}

fn chars(text: &str) -> u64 {
    u64::from(estimate_tokens_for_chars(text.chars().count()))
}

fn estimate(char_count: usize) -> u64 {
    u64::from(estimate_tokens_for_chars(char_count))
}

/// One prefix per History, no retained messages. Round only after summing each
/// category: adding per-message token estimates would accumulate rounding errors.
#[derive(Clone, Default)]
pub(crate) struct HistoryPrefix {
    len: usize,
    chars: HistoryChars,
}

impl HistoryPrefix {
    pub(crate) fn count(
        &mut self,
        messages: &[Arc<Message>],
        summary: Option<&str>,
    ) -> HistoryChars {
        let added = &messages[self.len..];
        // Appending results can change the pairing repair of the last tool call,
        // even across parked user messages. Never freeze that open group.
        let open = added
            .iter()
            .rposition(|m| !matches!(m.role, Role::User | Role::Tool))
            .filter(|&i| added[i].role == Role::Assistant && added[i].has_tool_uses());
        let (closed, pending) = added.split_at(open.unwrap_or(added.len()));
        self.chars.extend_wire(closed);
        self.len += closed.len();
        let mut counts = self.chars;
        counts.extend_wire(pending);
        if let Some(text) = summary {
            counts.conversation += crate::agent::SUMMARY_PREFIX.len() + text.chars().count();
        }
        counts
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct HistoryChars {
    results: usize,
    conversation: usize,
}

impl HistoryChars {
    fn extend_wire(&mut self, messages: &[Arc<Message>]) {
        if messages
            .iter()
            .any(|m| m.role == Role::Tool || m.has_tool_uses())
        {
            let (wire, _) = crate::agent::sanitize_tool_pairing(messages);
            self.extend(&wire);
        } else {
            self.extend(messages);
        }
    }

    fn count(messages: &[Arc<Message>]) -> Self {
        let mut chars = Self::default();
        chars.extend(messages);
        chars
    }

    fn extend(&mut self, messages: &[Arc<Message>]) {
        for message in messages {
            if let [ContentBlock::ToolResult { content, .. }] = message.content.as_slice() {
                self.results = self.results.saturating_add(content.chars().count());
                continue;
            }
            let mut conversation = message.char_len();
            for block in &message.content {
                if let ContentBlock::ToolResult { content, .. } = block {
                    let chars = content.chars().count();
                    self.results = self.results.saturating_add(chars);
                    conversation = conversation.saturating_sub(chars);
                }
            }
            self.conversation = self.conversation.saturating_add(conversation);
        }
    }
}

#[cfg(test)]
#[path = "attribution_tests.rs"]
mod attribution_tests;
