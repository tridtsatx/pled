//! The idle compaction summary asked of the cached prompt itself (`[context.idle]`).
//!
//! While the agent is idle the provider still caches its last request: system
//! prompt, tools and history. Re-sending exactly that prefix — the unshaken
//! `history.for_model()` — plus one trailing instruction makes the history a cache
//! read instead of a full-price rendered transcript.
//!
//! The instruction asks for the WHOLE conversation, never for a span: the wire
//! numbering of messages differs from ours (tool runs merged, reasoning items
//! expanded) and the first kept message may have no text to point at, so a boundary
//! the model misreads would silently drop the messages between its cut and ours.
//! The pipeline keeps its tail as usual; that the summary covers it too only
//! repeats information.

use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_provider::CompletionRequest;
use pled_harness_types::Message;

use super::pipeline::Summarizer;
use super::summarizer::{ProviderSummarizer, collect_text};
use super::{ActiveRequest, active_request_note, prompt};
use crate::CoreError;

/// Output cap of the in-place summary: the 16 000-char body cap plus room for
/// reasoning, which counts against the same limit on reasoning models.
pub(super) const HOT_SUMMARY_MAX_OUTPUT_TOKENS: u32 = 8_192;

pub(super) struct HotSummarizer<'a> {
    /// The cached request without its messages (model, system, tools, effort).
    pub prefix: &'a CompletionRequest,
    /// `history.for_model()` at the compaction snapshot: what the cache holds.
    pub conversation: Vec<Arc<Message>>,
    /// The turn requests' `history_cut_at` for `conversation` (`economy::mid_edit_point`).
    pub history_cut_at: Option<usize>,
    pub has_previous: bool,
    pub active_request: Option<ActiveRequest>,
    /// The transcript path (an answer that fails or is no summary falls back to it)
    /// and the usage sink of the whole compaction.
    pub fallback: &'a ProviderSummarizer<'a>,
}

pub(super) fn instruction(has_previous: bool, active: Option<&ActiveRequest>) -> String {
    let text = prompt::in_place_instructions(has_previous);
    match active {
        Some(request) => format!("{}\n\n{text}", active_request_note(request)),
        None => text,
    }
}

#[async_trait]
impl Summarizer for HotSummarizer<'_> {
    async fn summarize(&self, request: Vec<Message>) -> Result<String, CoreError> {
        self.fallback.summarize(request).await
    }

    async fn summarize_in_place(&self) -> Option<Result<String, CoreError>> {
        let instruction = instruction(self.has_previous, self.active_request.as_ref());
        let mut messages = self.conversation.clone();
        messages.push(Arc::new(Message::user(instruction)));
        let req = CompletionRequest {
            cache_breakpoints: Vec::new(),
            history_cut_at: self.history_cut_at,
            messages,
            max_output_tokens: Some(HOT_SUMMARY_MAX_OUTPUT_TOKENS),
            ..self.prefix.clone()
        };
        let provider = match self.fallback.provider().await {
            Ok(provider) => provider,
            Err(error) => return Some(Err(error)),
        };
        let (text, usage) = collect_text(provider.as_ref(), req).await;
        self.fallback.spend(usage);
        Some(text)
    }
}
