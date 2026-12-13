//! Streaming SSE decoder for the Anthropic Messages API.

use std::collections::VecDeque;
use std::time::Duration;

use futures::StreamExt;
use pled_harness_types::{CallId, Effort, StopReason, StreamEvent, Usage};
use serde_json::Value;

use crate::sse::SseParser;
use crate::timeouts::StreamWaits;
use crate::{EventStream, ProviderError, ResponseStage};

/// Bookkeeping state across Anthropic SSE chunks.
#[derive(Default)]
pub struct AnthropicState {
    pub model: Option<String>,
    /// Anthropic's own `input_tokens`: the uncached tail only, without the
    /// cache reads and writes. The emitted [`Usage`] adds those back.
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub message_start_emitted: bool,
    pub message_end_emitted: bool,
    pub stream_ended: bool,
}

/// Parse one Anthropic SSE JSON payload into stream events.
pub fn parse_anthropic_payload(
    json: &Value,
    state: &mut AnthropicState,
) -> Result<Vec<StreamEvent>, ProviderError> {
    let mut events = Vec::new();

    let event_type = json.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match event_type {
        "message_start" => {
            if let Some(msg) = json.get("message") {
                if let Some(m) = msg.get("model").and_then(|v| v.as_str()) {
                    state.model = Some(m.to_string());
                }
                if let Some(usage) = msg.get("usage") {
                    if let Some(inp) = usage.get("input_tokens").and_then(|v| v.as_u64()) {
                        state.input_tokens = inp;
                    }
                    if let Some(cache_read) = usage
                        .get("cache_read_input_tokens")
                        .and_then(|v| v.as_u64())
                    {
                        state.cache_read_tokens = cache_read;
                    }
                    if let Some(cache_write) = usage
                        .get("cache_creation_input_tokens")
                        .and_then(|v| v.as_u64())
                    {
                        state.cache_write_tokens = cache_write;
                    }
                }
            }
        }
        "content_block_start" => {
            let index = json
                .get("index")
                .and_then(|v| v.as_u64())
                .map(|i| i as u32)
                .unwrap_or(0);
            if let Some(cb) = json.get("content_block") {
                match cb.get("type").and_then(|v| v.as_str()) {
                    Some("text") => {
                        if let Some(text) = cb.get("text").and_then(|v| v.as_str())
                            && !text.is_empty()
                        {
                            events.push(StreamEvent::TextDelta {
                                text: text.to_string(),
                            });
                        }
                    }
                    Some("thinking") => {
                        if let Some(thinking) = cb.get("thinking").and_then(|v| v.as_str())
                            && !thinking.is_empty()
                        {
                            events.push(StreamEvent::ReasoningDelta {
                                text: thinking.to_string(),
                            });
                        }
                    }
                    Some("tool_use") => {
                        let id = cb
                            .get("id")
                            .and_then(|v| v.as_str())
                            .map(CallId::new)
                            .unwrap_or_else(CallId::generate);
                        let name = cb
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        events.push(StreamEvent::ToolCallStart { index, id, name });
                    }
                    _ => {}
                }
            }
        }
        "content_block_delta" => {
            let index = json
                .get("index")
                .and_then(|v| v.as_u64())
                .map(|i| i as u32)
                .unwrap_or(0);
            if let Some(delta) = json.get("delta") {
                match delta.get("type").and_then(|v| v.as_str()) {
                    Some("text_delta") => {
                        if let Some(text) = delta.get("text").and_then(|v| v.as_str())
                            && !text.is_empty()
                        {
                            events.push(StreamEvent::TextDelta {
                                text: text.to_string(),
                            });
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(thinking) = delta.get("thinking").and_then(|v| v.as_str())
                            && !thinking.is_empty()
                        {
                            events.push(StreamEvent::ReasoningDelta {
                                text: thinking.to_string(),
                            });
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(partial) = delta.get("partial_json").and_then(|v| v.as_str())
                            && !partial.is_empty()
                        {
                            events.push(StreamEvent::ToolCallArgsDelta {
                                index,
                                delta: partial.to_string(),
                            });
                        }
                    }
                    Some("signature_delta") => {}
                    _ => {}
                }
            }
        }
        "content_block_stop" => {}
        "message_delta" => {
            if let Some(usage) = json.get("usage")
                && let Some(out) = usage.get("output_tokens").and_then(|v| v.as_u64())
            {
                state.output_tokens = out;
            }
            events.push(StreamEvent::Usage(Usage {
                // `Usage::input_tokens` is the whole prompt, cached part included.
                input_tokens: state
                    .input_tokens
                    .saturating_add(state.cache_read_tokens)
                    .saturating_add(state.cache_write_tokens),
                output_tokens: state.output_tokens,
                reasoning_tokens: state.reasoning_tokens,
                cache_read_tokens: state.cache_read_tokens,
                cache_write_tokens: state.cache_write_tokens,
            }));
            if let Some(delta) = json.get("delta")
                && let Some(sr) = delta.get("stop_reason").and_then(|v| v.as_str())
            {
                let stop = match sr {
                    "end_turn" => StopReason::EndTurn,
                    "tool_use" => StopReason::ToolUse,
                    "max_tokens" => StopReason::MaxTokens,
                    "stop_sequence" => StopReason::EndTurn,
                    // A safety classifier declined the request (HTTP 200).
                    "refusal" => StopReason::ContentFilter,
                    other => StopReason::Other(other.to_string()),
                };
                events.push(StreamEvent::MessageEnd { stop });
                state.message_end_emitted = true;
            }
        }
        "message_stop" => {
            if !state.message_end_emitted {
                events.push(StreamEvent::MessageEnd {
                    stop: StopReason::EndTurn,
                });
                state.message_end_emitted = true;
            }
            state.stream_ended = true;
        }
        "ping" => {}
        "error" => return Err(crate::stream_error::stream_error_to_provider_error(json)),
        _ => {}
    }

    Ok(events)
}

pub(crate) fn create_anthropic_event_stream(
    response: reqwest::Response,
    req_model: String,
    stream_idle_secs: u64,
    effort: Effort,
) -> EventStream {
    let waits = StreamWaits::new(stream_idle_secs, effort);

    struct StreamContext<S> {
        byte_stream: S,
        parser: SseParser,
        state: AnthropicState,
        pending_events: VecDeque<StreamEvent>,
        pending_error: Option<ProviderError>,
        received_any_bytes: bool,
        waits: Option<StreamWaits>,
        stall: pled_harness_net::StallWatch,
    }

    let initial = StreamContext {
        stall: pled_harness_net::StallWatch::new(&response),
        byte_stream: Box::pin(response.bytes_stream()),
        parser: SseParser::new(),
        state: AnthropicState {
            model: Some(req_model),
            ..AnthropicState::default()
        },
        pending_events: VecDeque::new(),
        pending_error: None,
        received_any_bytes: false,
        waits,
    };

    let stream = futures::stream::unfold(initial, |mut ctx| async move {
        loop {
            if let Some(event) = ctx.pending_events.pop_front() {
                return Some((Ok(event), ctx));
            }

            if let Some(err) = ctx.pending_error.take() {
                ctx.state.stream_ended = true;
                return Some((Err(err), ctx));
            }

            if ctx.state.stream_ended {
                return None;
            }

            let waited_secs = ctx.waits.map(|w| {
                if ctx.received_any_bytes {
                    w.idle_secs
                } else {
                    w.first_byte_secs
                }
            });
            let next_chunk = match waited_secs {
                Some(secs) => {
                    tokio::time::timeout(Duration::from_secs(secs), ctx.byte_stream.next()).await
                }
                None => Ok(ctx.byte_stream.next().await),
            };

            match next_chunk {
                Err(_) => {
                    ctx.state.stream_ended = true;
                    ctx.stall.stalled();
                    let secs = waited_secs.unwrap_or(0);
                    let err = if ctx.received_any_bytes {
                        ProviderError::IdleTimeout(secs)
                    } else {
                        ProviderError::NoResponse {
                            provider: String::new(),
                            stage: ResponseStage::FirstByte,
                            secs,
                        }
                    };
                    return Some((Err(err), ctx));
                }
                Ok(Some(Ok(bytes))) => {
                    if !bytes.is_empty() {
                        ctx.received_any_bytes = true;
                    }
                    // The lossy copy + redact scan run per network chunk — only
                    // when `trace` is actually on (off in release builds).
                    if log::log_enabled!(log::Level::Trace) {
                        let chunk_str = String::from_utf8_lossy(&bytes);
                        let chunk_redacted = crate::redact(&chunk_str);
                        log::trace!("anthropic response chunk: {chunk_redacted}");
                    }
                    let payloads = ctx.parser.feed(bytes.as_ref());
                    for payload in payloads {
                        let json = match serde_json::from_str::<Value>(&payload) {
                            Ok(j) => j,
                            Err(e) => {
                                ctx.state.stream_ended = true;
                                ctx.pending_error = Some(ProviderError::Malformed(format!(
                                    "invalid Anthropic SSE JSON: {e}: {}",
                                    crate::error_body_message(&payload)
                                )));
                                break;
                            }
                        };

                        match parse_anthropic_payload(&json, &mut ctx.state) {
                            Err(err) => {
                                ctx.state.stream_ended = true;
                                ctx.pending_error = Some(err);
                                break;
                            }
                            Ok(events) => {
                                for event in events {
                                    if !ctx.state.message_start_emitted
                                        && matches!(
                                            event,
                                            StreamEvent::TextDelta { .. }
                                                | StreamEvent::ReasoningDelta { .. }
                                                | StreamEvent::ToolCallStart { .. }
                                                | StreamEvent::ToolCallArgsDelta { .. }
                                                | StreamEvent::Usage(_)
                                        )
                                    {
                                        ctx.pending_events.push_back(StreamEvent::MessageStart {
                                            model: ctx.state.model.clone(),
                                        });
                                        ctx.state.message_start_emitted = true;
                                    }
                                    ctx.pending_events.push_back(event);
                                }
                            }
                        }
                    }
                }
                Ok(Some(Err(err))) => {
                    ctx.state.stream_ended = true;
                    return Some((Err(ProviderError::Transport(err.to_string())), ctx));
                }
                Ok(None) => {
                    ctx.state.stream_ended = true;
                    if !ctx.state.message_end_emitted {
                        ctx.pending_events.push_back(StreamEvent::MessageEnd {
                            stop: StopReason::EndTurn,
                        });
                        ctx.state.message_end_emitted = true;
                    }
                }
            }
        }
    });

    Box::pin(stream)
}
