//! Scripted provider for core and daemon tests. Always compiled (small).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{CallId, ModelInfo, StopReason, StreamEvent, Usage};
use serde_json::Value;
use tokio::sync::Semaphore;

use crate::{CompletionRequest, EventStream, Provider, ProviderError};

#[cfg(test)]
#[path = "mock_tests.rs"]
mod mock_tests;

#[derive(Clone, Debug)]
pub enum MockResponse {
    /// Streams the text in ~8-char deltas, then `MessageEnd{EndTurn}`.
    Text(String),
    /// Optional text, then tool calls `(name, input)` with generated ids, `MessageEnd{ToolUse}`.
    ToolCalls {
        text: Option<String>,
        calls: Vec<(String, Value)>,
    },
    /// Reasoning deltas, then text.
    ReasoningThenText { reasoning: String, text: String },
    /// Fails the `complete` call.
    Error(String),
    /// Refuses the request before opening a stream.
    ContextLength(String),
    /// Refuses an open stream after these events.
    StreamContextLength {
        before: Vec<StreamEvent>,
        message: String,
    },
    /// Emits half the text, sleeps `delay`, then the rest (for interrupt tests).
    Slow { text: String, delay: Duration },
    /// Emits half the text, then the rest once `gate` hands out a permit (the
    /// response keeps it): the test, not a clock, decides when the turn goes on.
    Gated { text: String, gate: Arc<Semaphore> },
}

pub struct MockProvider {
    id: String,
    scripts: Mutex<VecDeque<MockResponse>>,
    requests: Mutex<Vec<CompletionRequest>>,
    /// Off for the daemon's `PLED_MOCK_PROVIDER` mock: a long run would keep every
    /// request (each with the whole history) and grow quadratically with the turns.
    record_requests: bool,
    /// What every response reports (`set_usage`).
    usage: Mutex<Usage>,
    models: Mutex<Vec<ModelInfo>>,
    list_models_calls: std::sync::atomic::AtomicUsize,
    list_models_delay: Mutex<Option<Duration>>,
    /// When set, `list_models` waits for a permit: a test decides when a slow catalog lands.
    list_models_gate: Mutex<Option<std::sync::Arc<tokio::sync::Semaphore>>>,
    list_models_error: Mutex<Option<String>>,
    /// What [`Provider::fallback_models`] shows while a live fetch fails.
    fallback: Mutex<Vec<ModelInfo>>,
    prompt_cache_ttl: Mutex<Option<Duration>>,
    effort_update_wire: Mutex<Option<crate::effort_updates::EffortUpdateWire>>,
    stt_responses: Mutex<VecDeque<Result<String, String>>>,
    stt_stream_events: Mutex<VecDeque<Vec<crate::SttStreamEvent>>>,
}

impl MockProvider {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            scripts: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
            record_requests: true,
            usage: Mutex::new(Usage {
                input_tokens: 100,
                output_tokens: 20,
                ..Usage::default()
            }),
            models: Mutex::new(Vec::new()),
            list_models_calls: std::sync::atomic::AtomicUsize::new(0),
            list_models_delay: Mutex::new(None),
            list_models_gate: Mutex::new(None),
            list_models_error: Mutex::new(None),
            fallback: Mutex::new(Vec::new()),
            prompt_cache_ttl: Mutex::new(None),
            effort_update_wire: Mutex::new(None),
            stt_responses: Mutex::new(VecDeque::new()),
            stt_stream_events: Mutex::new(VecDeque::new()),
        }
    }

    pub fn push_stt(&self, response: Result<String, String>) {
        if let Ok(mut guard) = self.stt_responses.lock() {
            guard.push_back(response);
        }
    }

    pub fn push_stt_stream(&self, events: Vec<crate::SttStreamEvent>) {
        if let Ok(mut guard) = self.stt_stream_events.lock() {
            guard.push_back(events);
        }
    }

    /// The usage every later response reports (default 100 in, 20 out).
    pub fn set_usage(&self, usage: Usage) {
        *self.usage.lock().unwrap_or_else(|p| p.into_inner()) = usage;
    }

    fn usage(&self) -> Usage {
        *self.usage.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// What [`Provider::prompt_cache_ttl`] reports (default `None`: no cache).
    pub fn set_prompt_cache_ttl(&self, ttl: Option<Duration>) {
        if let Ok(mut guard) = self.prompt_cache_ttl.lock() {
            *guard = ttl;
        }
    }

    /// Enable cache-safe mid-conversation effort updates for tests (using the given wire shape).
    pub fn with_effort_updates(self, enabled: bool) -> Self {
        let wire =
            enabled.then_some(crate::effort_updates::EffortUpdateWire::AnthropicOutputConfig);
        if let Ok(mut guard) = self.effort_update_wire.lock() {
            *guard = wire;
        }
        self
    }

    /// Set a specific [`crate::effort_updates::EffortUpdateWire`] for tests.
    pub fn set_effort_update_wire(&self, wire: Option<crate::effort_updates::EffortUpdateWire>) {
        if let Ok(mut guard) = self.effort_update_wire.lock() {
            *guard = wire;
        }
    }

    pub fn set_models(&self, models: Vec<ModelInfo>) {
        if let Ok(mut guard) = self.models.lock() {
            *guard = models;
        }
    }

    pub fn set_list_models_delay(&self, delay: Duration) {
        if let Ok(mut guard) = self.list_models_delay.lock() {
            *guard = Some(delay);
        }
    }

    /// Holds every `list_models` call until the returned gate gets a permit
    /// (`gate.add_permits(1)` releases one call).
    pub fn gate_list_models(&self) -> std::sync::Arc<tokio::sync::Semaphore> {
        let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
        if let Ok(mut guard) = self.list_models_gate.lock() {
            *guard = Some(gate.clone());
        }
        gate
    }

    /// The static list [`Provider::fallback_models`] answers with (default: none).
    pub fn set_fallback_models(&self, models: Vec<ModelInfo>) {
        if let Ok(mut guard) = self.fallback.lock() {
            *guard = models;
        }
    }

    pub fn set_list_models_error(&self, err: Option<String>) {
        if let Ok(mut guard) = self.list_models_error.lock() {
            *guard = err;
        }
    }

    pub fn list_models_count(&self) -> usize {
        self.list_models_calls
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn push(&self, response: MockResponse) {
        if let Ok(mut guard) = self.scripts.lock() {
            guard.push_back(response);
        }
    }

    /// Stop keeping received requests: [`Self::requests`] then stays empty.
    pub fn without_request_log(mut self) -> Self {
        self.record_requests = false;
        self
    }

    /// Every request received so far (clones).
    pub fn requests(&self) -> Vec<CompletionRequest> {
        self.requests.lock().map(|r| r.clone()).unwrap_or_default()
    }

    pub fn pending(&self) -> usize {
        self.scripts.lock().map(|s| s.len()).unwrap_or(0)
    }
}

fn chunk_chars(s: &str, chunk_size: usize) -> Vec<String> {
    if s.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = s.chars().collect();
    chars
        .chunks(chunk_size)
        .map(|c| c.iter().collect::<String>())
        .collect()
}

impl MockProvider {
    pub(crate) fn respond(&self, script: MockResponse) -> Result<EventStream, ProviderError> {
        match script {
            MockResponse::Text(text) => {
                let mut events = Vec::new();
                for chunk in chunk_chars(&text, 8) {
                    events.push(StreamEvent::TextDelta { text: chunk });
                }
                events.push(StreamEvent::Usage(self.usage()));
                events.push(StreamEvent::MessageEnd {
                    stop: StopReason::EndTurn,
                });
                Ok(Box::pin(tokio_stream::iter(events.into_iter().map(Ok))))
            }
            MockResponse::ToolCalls { text, calls } => {
                let mut events = Vec::new();
                if let Some(t) = text {
                    for chunk in chunk_chars(&t, 8) {
                        events.push(StreamEvent::TextDelta { text: chunk });
                    }
                }
                for (i, (name, input)) in calls.into_iter().enumerate() {
                    let call_id = CallId::generate();
                    events.push(StreamEvent::ToolCallStart {
                        index: i as u32,
                        id: call_id,
                        name,
                    });
                    events.push(StreamEvent::ToolCallArgsDelta {
                        index: i as u32,
                        delta: input.to_string(),
                    });
                }
                events.push(StreamEvent::Usage(self.usage()));
                events.push(StreamEvent::MessageEnd {
                    stop: StopReason::ToolUse,
                });
                Ok(Box::pin(tokio_stream::iter(events.into_iter().map(Ok))))
            }
            MockResponse::ReasoningThenText { reasoning, text } => {
                let mut events = Vec::new();
                for chunk in chunk_chars(&reasoning, 8) {
                    events.push(StreamEvent::ReasoningDelta { text: chunk });
                }
                for chunk in chunk_chars(&text, 8) {
                    events.push(StreamEvent::TextDelta { text: chunk });
                }
                events.push(StreamEvent::Usage(self.usage()));
                events.push(StreamEvent::MessageEnd {
                    stop: StopReason::EndTurn,
                });
                Ok(Box::pin(tokio_stream::iter(events.into_iter().map(Ok))))
            }
            MockResponse::Error(msg) => Err(ProviderError::Http {
                status: 500,
                message: msg,
            }),
            MockResponse::ContextLength(message) => Err(ProviderError::ContextLength(message)),
            MockResponse::StreamContextLength { before, message } => {
                let events = before
                    .into_iter()
                    .map(Ok)
                    .chain([Err(ProviderError::ContextLength(message))]);
                Ok(Box::pin(tokio_stream::iter(events)))
            }
            MockResponse::Slow { text, delay } => {
                Ok(paused(text, Pause::Sleep(delay), self.usage()))
            }
            MockResponse::Gated { text, gate } => Ok(paused(text, Pause::Gate(gate), self.usage())),
        }
    }
}

#[async_trait]
impl Provider for MockProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
        if self.record_requests {
            self.requests
                .lock()
                .map_err(|_| ProviderError::Config("mock lock poisoned".to_string()))?
                .push(req);
        }

        let script = self
            .scripts
            .lock()
            .map_err(|_| ProviderError::Config("mock lock poisoned".to_string()))?
            .pop_front()
            .ok_or_else(|| ProviderError::Config("mock: no scripted response".to_string()))?;
        self.respond(script)
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        self.list_models_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let delay = self.list_models_delay.lock().ok().and_then(|g| *g);
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        let gate = self.list_models_gate.lock().ok().and_then(|g| g.clone());
        if let Some(gate) = gate {
            // A closed gate releases every waiter; a permit is consumed per call.
            if let Ok(permit) = gate.acquire().await {
                permit.forget();
            }
        }
        if let Some(err) = self.list_models_error.lock().ok().and_then(|g| g.clone()) {
            return Err(ProviderError::Transport(err));
        }
        let custom = self
            .models
            .lock()
            .ok()
            .map(|g| g.clone())
            .unwrap_or_default();
        if custom.is_empty() {
            Ok(vec![self.model_info("mock-model")])
        } else {
            Ok(custom)
        }
    }

    fn fallback_models(&self) -> Vec<ModelInfo> {
        self.fallback
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        let mut info = ModelInfo {
            route: pled_harness_types::ModelRoute::new(self.id.clone(), model),
            display_name: model.to_string(),
            context_window: Some(32_000),
            supports_reasoning: true,
            // Scripted, so it "sees" anything: image paths are exercised end to end.
            supports_vision: true,
            supported_efforts: None,
            supports_effort_updates: self.supports_effort_updates(model),
            pricing: None,
            kind: crate::model_meta::kind_from_id(model),
            ..Default::default()
        };
        crate::model_meta::finish(&mut info);
        info
    }

    fn prompt_cache_ttl(&self, _model: &str) -> Option<Duration> {
        self.prompt_cache_ttl.lock().ok().and_then(|g| *g)
    }

    fn effort_update_wire(&self, _model: &str) -> Option<crate::effort_updates::EffortUpdateWire> {
        self.effort_update_wire.lock().ok().and_then(|g| *g)
    }

    fn supports_stt(&self) -> bool {
        true
    }

    fn supports_stt_stream(&self, _model: &str) -> bool {
        self.stt_stream_events
            .lock()
            .ok()
            .is_some_and(|g| !g.is_empty())
    }

    async fn transcribe(&self, _req: crate::SttRequest) -> Result<String, ProviderError> {
        let next = self
            .stt_responses
            .lock()
            .map_err(|_| ProviderError::Config("mock lock poisoned".to_string()))?
            .pop_front()
            .unwrap_or_else(|| Ok("mock transcript".to_string()));
        next.map_err(ProviderError::Transport)
    }

    async fn start_stt_stream(
        &self,
        _req: crate::SttRequest,
    ) -> Result<crate::SttSession, ProviderError> {
        let scripted = self
            .stt_stream_events
            .lock()
            .map_err(|_| ProviderError::Config("mock lock poisoned".to_string()))?
            .pop_front()
            .ok_or_else(|| ProviderError::Config("mock: no scripted STT stream".to_string()))?;
        let (input_tx, mut input_rx) = tokio::sync::mpsc::channel(16);
        let (event_tx, event_rx) = tokio::sync::mpsc::channel(16);
        tokio::spawn(async move {
            let mut partials = Vec::new();
            let mut final_ev = None;
            for ev in scripted {
                match ev {
                    crate::SttStreamEvent::Partial(_) => partials.push(ev),
                    other => {
                        final_ev = Some(other);
                        break;
                    }
                }
            }
            let mut emitted_partials = false;
            while let Some(cmd) = input_rx.recv().await {
                match cmd {
                    crate::SttStreamInput::Chunk(_) if !emitted_partials => {
                        emitted_partials = true;
                        for ev in partials.drain(..) {
                            let _ = event_tx.send(ev).await;
                        }
                    }
                    crate::SttStreamInput::Chunk(_) => {}
                    crate::SttStreamInput::Finish => {
                        for ev in partials.drain(..) {
                            let _ = event_tx.send(ev).await;
                        }
                        if let Some(ev) = final_ev.take() {
                            let _ = event_tx.send(ev).await;
                        }
                        break;
                    }
                    crate::SttStreamInput::Cancel => break,
                }
            }
        });
        Ok(crate::SttSession {
            input: input_tx,
            events: event_rx,
        })
    }
}

/// Where a paused response waits between its two halves.
#[derive(Clone)]
enum Pause {
    Sleep(Duration),
    /// Until the gate hands out a permit, which the response keeps.
    Gate(Arc<Semaphore>),
}

/// Half the text, the pause, then the rest.
fn paused(text: String, pause: Pause, usage: Usage) -> EventStream {
    let chars: Vec<char> = text.chars().collect();
    let mid = chars.len() / 2;
    let first_half: String = chars[..mid].iter().collect();
    let second_half: String = chars[mid..].iter().collect();
    let first_chunks = chunk_chars(&first_half, 8);
    let second_chunks = chunk_chars(&second_half, 8);

    enum SlowState {
        First(VecDeque<String>),
        Delay,
        Second(VecDeque<String>),
        Usage,
        End,
        Done,
    }

    let initial_state = SlowState::First(first_chunks.into());

    let stream = futures::stream::unfold(initial_state, move |mut state| {
        let second_chunks = second_chunks.clone();
        let pause = pause.clone();
        async move {
            loop {
                match state {
                    SlowState::First(ref mut chunks) => {
                        if let Some(chunk) = chunks.pop_front() {
                            return Some((Ok(StreamEvent::TextDelta { text: chunk }), state));
                        }
                        state = SlowState::Delay;
                    }
                    SlowState::Delay => {
                        match &pause {
                            Pause::Sleep(delay) => tokio::time::sleep(*delay).await,
                            Pause::Gate(gate) => {
                                if let Ok(permit) = gate.acquire().await {
                                    permit.forget();
                                }
                            }
                        }
                        state = SlowState::Second(second_chunks.clone().into());
                    }
                    SlowState::Second(ref mut chunks) => {
                        if let Some(chunk) = chunks.pop_front() {
                            return Some((Ok(StreamEvent::TextDelta { text: chunk }), state));
                        }
                        state = SlowState::Usage;
                    }
                    SlowState::Usage => {
                        state = SlowState::End;
                        return Some((Ok(StreamEvent::Usage(usage)), state));
                    }
                    SlowState::End => {
                        state = SlowState::Done;
                        return Some((
                            Ok(StreamEvent::MessageEnd {
                                stop: StopReason::EndTurn,
                            }),
                            state,
                        ));
                    }
                    SlowState::Done => {
                        return None;
                    }
                }
            }
        }
    });

    Box::pin(stream)
}
