//! Loop-transport [`Summarizer`] implementation: produces a compaction summary
//! by running Pled Harness's compaction prompt as a silent turn on the agent's live
//! external CLI session (or a temporary session if none is open yet).
//!
//! Output is collected strictly from `StreamEvent::TextDelta` and is NEVER
//! pushed into transcript cells or history as a normal assistant message.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use async_trait::async_trait;
use futures::StreamExt;
use pled_harness_transport::{
    McpServerSpec, SessionSpec, SystemPrompt, TransportEvent, TransportSession, UserInput,
};
use pled_harness_types::{Message, ModelRoute, StreamEvent, Usage};

use super::pipeline::Summarizer;
use super::summarizer::check_stop;
use super::{ActiveRequest, active_request_note, prompt};
use crate::CoreError;
use crate::agent::Agent;
use crate::session::Session;
use crate::turn::external::usage::ExternalUsage;

/// Summary generator for loop-transport agents.
pub(super) struct TransportSummarizer<'a> {
    pub session: &'a Session,
    pub agent: &'a Agent,
    pub route: ModelRoute,
    pub has_previous: bool,
    pub active_request: Option<ActiveRequest>,
    sends: AtomicUsize,
}

impl<'a> TransportSummarizer<'a> {
    pub fn new(
        session: &'a Session,
        agent: &'a Agent,
        route: ModelRoute,
        has_previous: bool,
        active_request: Option<ActiveRequest>,
    ) -> Self {
        Self {
            session,
            agent,
            route,
            has_previous,
            active_request,
            sends: AtomicUsize::new(0),
        }
    }

    pub fn sends(&self) -> usize {
        self.sends.load(Ordering::Relaxed)
    }

    /// Reuse a live session only for the selected provider and model,
    /// releasing `agent.external` immediately before awaiting any RPC/stream.
    async fn live_session(&self) -> Option<Arc<dyn TransportSession>> {
        let guard = self.agent.external.lock().await;
        if self.session.providers.zdr_only() || self.session.zdr_active() {
            return None;
        }
        guard
            .as_ref()
            .filter(|state| {
                state.transport_id == self.route.provider && state.model == self.route.model
            })
            .map(|state| Arc::clone(&state.session))
    }
}

#[async_trait]
impl Summarizer for TransportSummarizer<'_> {
    async fn summarize_in_place(&self) -> Option<Result<String, CoreError>> {
        let ext_session = self.live_session().await?;
        let mut text = String::new();
        if let Some(active) = &self.active_request {
            text.push_str(&active_request_note(active));
            text.push_str("\n\n");
        }
        text.push_str(&prompt::in_place_instructions(self.has_previous));
        Some(
            self.collect_transport_summary(ext_session.as_ref(), text)
                .await,
        )
    }

    async fn summarize(&self, request: Vec<Message>) -> Result<String, CoreError> {
        let mut prompt_text = String::new();
        prompt_text.push_str(prompt::SUMMARY_SYSTEM);
        prompt_text.push_str("\n\n");
        if let Some(active) = &self.active_request {
            prompt_text.push_str(&active_request_note(active));
            prompt_text.push_str("\n\n");
        }
        for msg in &request {
            let body = msg.text();
            if !body.is_empty() {
                prompt_text.push_str(&body);
                prompt_text.push_str("\n\n");
            }
        }

        if let Some(ext_session) = self.live_session().await {
            return self
                .collect_transport_summary(ext_session.as_ref(), prompt_text)
                .await;
        }

        // No live session yet (e.g. manual `/compact` right after restart):
        // open a tool-less one-shot session on the transport, summarize, close.
        let provider = self.session.resolve_model(&self.route).await?;
        if provider.id() != self.route.provider {
            return Err(CoreError::Invalid(format!(
                "summary route {} unavailable",
                self.route
            )));
        }
        let Some(transport) = provider.loop_transport() else {
            return Err(CoreError::Invalid(format!(
                "provider '{}' is not a loop transport",
                self.route.provider
            )));
        };
        let spec = SessionSpec {
            cwd: self.session.meta().cwd,
            model: self.route.model.clone(),
            effort: None,
            system: SystemPrompt {
                stable: prompt::SUMMARY_SYSTEM.to_string(),
                dynamic: String::new(),
            },
            mcp: McpServerSpec {
                command: PathBuf::new(),
                args: Vec::new(),
                tools: Vec::new(),
                http: None,
            },
            native_web_search: false,
            resume: None,
            fork_from: None,
            seed: None,
        };
        let temp_session: Arc<dyn TransportSession> =
            Arc::from(transport.open(spec).await.map_err(|e| {
                CoreError::Invalid(format!("transport compaction open failed: {e}"))
            })?);
        let guard = TempSessionGuard(Some(Arc::clone(&temp_session)));
        let result = self
            .collect_transport_summary(temp_session.as_ref(), prompt_text)
            .await;
        guard.close().await;
        result
    }
}

struct TempSessionGuard(Option<Arc<dyn TransportSession>>);

impl TempSessionGuard {
    async fn close(mut self) {
        if let Some(session) = self.0.take() {
            session.close().await;
        }
    }
}

impl Drop for TempSessionGuard {
    fn drop(&mut self) {
        if let Some(session) = self.0.take()
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            handle.spawn(async move {
                session.close().await;
            });
        }
    }
}

impl TransportSummarizer<'_> {
    async fn collect_transport_summary(
        &self,
        ext_session: &dyn TransportSession,
        prompt_text: String,
    ) -> Result<String, CoreError> {
        let mut stream = ext_session
            .send(UserInput {
                text: prompt_text,
                images: Vec::new(),
            })
            .await
            .map_err(|err| {
                CoreError::Invalid(format!("transport compaction turn failed: {err}"))
            })?;
        self.sends.fetch_add(1, Ordering::Relaxed);
        let mut text = String::new();
        let mut billing = ExternalUsage::new(self.session, self.agent, &self.route, false);
        let mut total = Usage::default();
        let mut completion = Ok(());
        let finished = loop {
            match stream.next().await {
                None => break check_stop(None),
                Some(Ok(TransportEvent::Stream(StreamEvent::TextDelta { text: delta }))) => {
                    text.push_str(&delta);
                }
                Some(Ok(TransportEvent::Stream(StreamEvent::MessageStart { model }))) => {
                    billing.start(model, Instant::now()).await
                }
                Some(Ok(TransportEvent::Stream(StreamEvent::Usage(u)))) => billing.observe(u),
                Some(Ok(TransportEvent::Stream(StreamEvent::MessageEnd { stop }))) => {
                    completion = completion.and(check_stop(Some(stop)));
                    billing.end(Instant::now()).await
                }
                Some(Ok(TransportEvent::TurnUsage(usage))) => total = usage,
                Some(Ok(TransportEvent::TurnEnd { usage, stop })) => {
                    total = usage;
                    break completion.and(check_stop(Some(stop)));
                }
                Some(Ok(
                    TransportEvent::Stream(
                        StreamEvent::ReasoningDelta { .. }
                        | StreamEvent::ReasoningSignature { .. }
                        | StreamEvent::ToolCallStart { .. }
                        | StreamEvent::ToolCallArgsDelta { .. },
                    )
                    | TransportEvent::ContextTokens(_)
                    | TransportEvent::ContextWindow(_)
                    | TransportEvent::ExternalSessionId(_)
                    | TransportEvent::RateLimit(_)
                    | TransportEvent::NativeToolResult { .. },
                )) => {}
                Some(Err(err)) => {
                    break Err(CoreError::Invalid(format!(
                        "transport compaction stream failed: {err}"
                    )));
                }
            }
        };
        billing.finish(total).await;
        finished.map(|()| text)
    }
}
