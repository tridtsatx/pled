//! The summary model calls behind the pipeline's [`Summarizer`]: the provider
//! registry (rendered-transcript path), and the stand-in when ZDR refuses every
//! route. The in-place path over the cached prompt is `hot`.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pled_harness_provider::{CompletionRequest, Provider};
use pled_harness_types::{Message, ModelRoute, StopReason, StreamEvent, Usage};

use super::pipeline::Summarizer;
use super::{ActiveRequest, active_request_note, prompt};
use crate::CoreError;
use crate::measurements::Observation;
use crate::session::Session;

/// Summary model call backed by the provider registry.
pub(super) struct ProviderSummarizer<'a> {
    pub session: &'a Session,
    pub route: ModelRoute,
    pub cache_key: Option<String>,
    /// The executing request when the fold reaches it (see [`ActiveRequest`]):
    /// prepended to the summary request so the summary restates it.
    pub active_request: Option<ActiveRequest>,
    /// What each summary call of this compaction cost, in- and ex-place, one entry per
    /// request (a price step is chosen per request size). At most a few per compaction.
    spent: Mutex<Vec<(Usage, Observation)>>,
}

impl<'a> ProviderSummarizer<'a> {
    pub fn new(
        session: &'a Session,
        route: ModelRoute,
        cache_key: Option<String>,
        active_request: Option<ActiveRequest>,
    ) -> Self {
        Self {
            session,
            route,
            cache_key,
            active_request,
            spent: Mutex::new(Vec::new()),
        }
    }

    pub fn spend(&self, usage: Option<(Usage, Observation)>) {
        if let Some(usage) = usage {
            self.spent
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(usage);
        }
    }

    /// A fallback is not the selected tariff or necessarily inside session ZDR.
    pub(super) async fn provider(&self) -> Result<Arc<dyn Provider>, CoreError> {
        let provider = self.session.resolve_model(&self.route).await?;
        if provider.id() != self.route.provider {
            return Err(CoreError::Invalid(format!(
                "summary route {} unavailable",
                self.route
            )));
        }
        Ok(provider)
    }

    /// Every summary request made so far, one usage each.
    pub fn take_requests(&self) -> Vec<(Usage, Observation)> {
        std::mem::take(&mut *self.spent.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

#[async_trait]
impl Summarizer for ProviderSummarizer<'_> {
    async fn summarize(&self, mut request: Vec<Message>) -> Result<String, CoreError> {
        if let Some(active) = &self.active_request {
            let note = pled_harness_types::ContentBlock::Text {
                text: format!("{}\n\n", active_request_note(active)),
            };
            match request.first_mut() {
                Some(first) => first.content.insert(0, note),
                None => request.push(Message::user(active_request_note(active))),
            }
        }
        let provider = self.provider().await?;
        let req = CompletionRequest {
            cache_breakpoints: Vec::new(),
            history_cut_at: None,
            model: self.route.model.clone(),
            system_static: prompt::SUMMARY_SYSTEM.to_string(),
            system_dynamic: String::new(),
            messages: request.into_iter().map(Arc::new).collect(),
            tools: Vec::new(),
            effort: None,
            max_output_tokens: None,
            cache_key: self.cache_key.clone(),
            wait_observer: Default::default(),
        };
        let (text, usage) = collect_text(provider.as_ref(), req).await;
        self.spend(usage);
        text
    }
}

/// Only a normal completion can replace history. A clean EOF alone is not one.
pub(super) fn check_stop(stop: Option<StopReason>) -> Result<(), CoreError> {
    match stop {
        Some(StopReason::EndTurn) => Ok(()),
        Some(StopReason::MaxTokens | StopReason::ContentFilter | StopReason::ToolUse)
        | Some(StopReason::Other(_))
        | None => Err(CoreError::Invalid(format!("incomplete summary: {stop:?}"))),
    }
}

/// The reply's text (reasoning and tool calls — a summary never runs one — are
/// dropped) and, once the provider accepted the request, what it cost: the
/// reported usage, else an estimate (the request in, the streamed text out), so a
/// cut or failed stream is never free.
pub(super) async fn collect_text(
    provider: &dyn Provider,
    req: CompletionRequest,
) -> (Result<String, CoreError>, Option<(Usage, Observation)>) {
    use futures::StreamExt;

    let prompt_tokens = req.estimate_input_tokens();
    let started = std::time::Instant::now();
    let mut stream = match provider.complete(req).await {
        Ok(stream) => stream,
        Err(error) => return (Err(CoreError::Provider(error)), None),
    };
    let mut text = String::new();
    let mut reported = None;
    let mut stop = None;
    let finished = loop {
        match stream.next().await {
            None => break check_stop(stop),
            Some(Ok(StreamEvent::MessageEnd { stop: reason })) => stop = Some(reason),
            Some(Ok(StreamEvent::TextDelta { text: delta })) => text.push_str(&delta),
            Some(Ok(StreamEvent::Usage(usage))) => {
                crate::session_usage::update_snapshot(reported.get_or_insert_default(), usage);
            }
            Some(Ok(
                StreamEvent::MessageStart { .. }
                | StreamEvent::ReasoningDelta { .. }
                | StreamEvent::ReasoningSignature { .. }
                | StreamEvent::ToolCallStart { .. }
                | StreamEvent::ToolCallArgsDelta { .. },
            )) => {}
            Some(Err(error)) => break Err(CoreError::Provider(error)),
        }
    };
    let usage = reported.unwrap_or_else(|| Usage {
        input_tokens: u64::from(prompt_tokens),
        output_tokens: u64::from(pled_harness_types::estimate_tokens_for_chars(text.len())),
        ..Usage::default()
    });
    let observation = Observation {
        estimated: reported.is_none(),
        ..Observation::reported(started.elapsed())
    };
    (finished.map(|()| text), Some((usage, observation)))
}

/// Stands in for the summary model when no route may take the conversation (ZDR):
/// every call fails without leaving the process, so the pipeline still shakes and
/// folds the older span into its deterministic digest.
pub(super) struct RefusedSummarizer(pub String);

#[async_trait]
impl Summarizer for RefusedSummarizer {
    async fn summarize(&self, _request: Vec<Message>) -> Result<String, CoreError> {
        Err(CoreError::Invalid(self.0.clone()))
    }
}
