//! What a calibration run sends requests to: a provider's `complete` (the history is ours to
//! cut and edit) or a loop transport (the CLI owns the history, see [`crate::loop_target`]).

use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;
use pled_harness_provider::{CompletionRequest, Provider, ProviderError, redact};
use pled_harness_types::{Effort, Message, StreamEvent, Usage};
use tokio::time::Instant;

#[cfg(test)]
#[path = "target_tests.rs"]
mod target_tests;

/// One request: a system prompt, the whole history and the question at its end.
#[derive(Clone, Debug)]
pub struct Probe {
    pub system: String,
    pub messages: Vec<Message>,
    pub effort: Option<Effort>,
    pub max_output_tokens: u32,
    /// Providers that route by it (OpenAI) send equal keys to the same cache.
    pub cache_key: String,
}

/// The reasoning a reply carried, as the provider hands it back for the next request.
#[derive(Clone, Debug, PartialEq)]
pub struct Reasoning {
    pub text: String,
    pub signature: Option<String>,
}

/// What came back.
#[derive(Clone, Debug)]
pub struct Reading {
    pub usage: Usage,
    /// Request sent to the first output token (text, reasoning or a tool call).
    pub ttft_ms: Option<u64>,
    pub total_ms: u64,
    pub text: String,
    pub reasoning: Option<Reasoning>,
}

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    /// The provider refused the request itself (HTTP 4xx other than 429): for a history it
    /// accepted before the edit, that is the edit's doing.
    #[error("rejected ({status}): {message}")]
    Rejected { status: u16, message: String },
    #[error("{0}")]
    Failed(String),
    /// The target cannot do what the scenario needs (a loop transport cannot cut history).
    #[error("unsupported: {0}")]
    Unsupported(String),
}

/// Longest error text kept: replies can quote the request.
const MAX_ERROR_CHARS: usize = 300;

fn clip(text: &str) -> String {
    let text = redact(text);
    match text.char_indices().nth(MAX_ERROR_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

impl SendError {
    pub(crate) fn from_provider(err: &ProviderError) -> Self {
        match err {
            ProviderError::Http { status, message }
                if (400..500).contains(status) && *status != 429 =>
            {
                SendError::Rejected {
                    status: *status,
                    message: clip(message),
                }
            }
            other => SendError::Failed(clip(&other.to_string())),
        }
    }
}

#[async_trait]
pub trait Target: Send + Sync {
    /// Shown in the summary (`provider/model`).
    fn label(&self) -> String;
    /// Whether a probe may differ from the previous one before its end (cut, edit).
    fn can_cut(&self) -> bool;
    /// Release any conversations held across probes. Direct providers are stateless.
    async fn close_sessions(&self) {}
    async fn send(&self, probe: &Probe) -> Result<Reading, SendError>;
}

/// A provider's own request path: what the harness sends in a real turn.
pub struct ProviderTarget {
    provider: Arc<dyn Provider>,
    model: String,
}

impl ProviderTarget {
    pub fn new(provider: Arc<dyn Provider>, model: impl Into<String>) -> Self {
        Self {
            provider,
            model: model.into(),
        }
    }
}

#[async_trait]
impl Target for ProviderTarget {
    fn label(&self) -> String {
        format!("{}/{}", self.provider.id(), self.model)
    }

    fn can_cut(&self) -> bool {
        true
    }

    async fn send(&self, probe: &Probe) -> Result<Reading, SendError> {
        let req = CompletionRequest {
            model: self.model.clone(),
            system_static: probe.system.clone(),
            messages: probe.messages.iter().cloned().map(Arc::new).collect(),
            effort: probe.effort,
            max_output_tokens: Some(probe.max_output_tokens),
            cache_key: Some(probe.cache_key.clone()),
            ..CompletionRequest::default()
        };
        let started = Instant::now();
        let mut stream = self
            .provider
            .complete(req)
            .await
            .map_err(|e| SendError::from_provider(&e))?;
        let mut reading = Reading {
            usage: Usage::default(),
            ttft_ms: None,
            total_ms: 0,
            text: String::new(),
            reasoning: None,
        };
        let mut reasoning = String::new();
        let mut signature = None;
        while let Some(event) = stream.next().await {
            let event = event.map_err(|e| SendError::from_provider(&e))?;
            let first_output = matches!(
                event,
                StreamEvent::TextDelta { .. }
                    | StreamEvent::ReasoningDelta { .. }
                    | StreamEvent::ToolCallStart { .. }
            );
            if first_output && reading.ttft_ms.is_none() {
                reading.ttft_ms = Some(elapsed_ms(started));
            }
            match event {
                StreamEvent::TextDelta { text } => reading.text.push_str(&text),
                StreamEvent::ReasoningDelta { text } => reasoning.push_str(&text),
                StreamEvent::ReasoningSignature { signature: s, .. } => signature = Some(s),
                // Every usage event is cumulative: the last one is the request's.
                StreamEvent::Usage(usage) => reading.usage = usage,
                StreamEvent::MessageStart { .. }
                | StreamEvent::ToolCallStart { .. }
                | StreamEvent::ToolCallArgsDelta { .. }
                | StreamEvent::MessageEnd { .. } => {}
            }
        }
        reading.total_ms = elapsed_ms(started);
        if !reasoning.is_empty() || signature.is_some() {
            reading.reasoning = Some(Reasoning {
                text: reasoning,
                signature,
            });
        }
        Ok(reading)
    }
}

pub(crate) fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}
