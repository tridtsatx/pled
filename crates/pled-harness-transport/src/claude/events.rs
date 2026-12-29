//! Stdout stream-json event decoding for Claude Code.
//!
//! Verified against live captures from Claude Code 2.1.326 (`eventsB.jsonl`,
//! `eventsC.jsonl`).

use std::collections::HashSet;

use pled_harness_types::{CallId, StopReason, StreamEvent, Usage};
use serde_json::Value;

use super::control;
use super::wire::{
    decode_user_native_results, extract_result_error, extract_tool_result_text, is_mcp_tool_name,
    map_stop_reason, parse_rate_windows, parse_result_usage, strip_mcp_prefix,
};
use crate::{TransportError, TransportEvent};

/// Maximum bytes of malformed line included in a `Protocol` error preview.
const MAX_ERROR_PREVIEW_BYTES: usize = 200;

/// Result of decoding one stdout JSON line during a turn.
#[derive(Debug)]
pub(crate) enum DecodedLine {
    /// Emit `events` (possibly empty) and continue reading stdout.
    Continue {
        events: Vec<TransportEvent>,
        session_id: Option<String>,
    },
    /// Emit `events` (ending with `TurnEnd`) and finish the turn cleanly.
    TurnFinished {
        events: Vec<TransportEvent>,
        session_id: Option<String>,
    },
    /// Emit any preceding `events` (e.g. `ExternalSessionId`), then yield `error`
    /// and finish the turn. The process remains alive for subsequent turns.
    TurnError {
        events: Vec<TransportEvent>,
        error: TransportError,
        session_id: Option<String>,
    },
}

/// Per-request usage accumulator across `message_start` and `message_delta`.
#[derive(Default)]
struct PendingRequestUsage {
    raw_input: u64,
    cache_read: u64,
    cache_write: u64,
    output: u64,
    reasoning: u64,
    seen: bool,
}

impl PendingRequestUsage {
    fn update_from_value(&mut self, u: &Value) {
        if !u.is_object() {
            return;
        }
        if let Some(v) = u.get("input_tokens").and_then(Value::as_u64) {
            self.raw_input = v;
            self.seen = true;
        }
        if let Some(v) = u.get("cache_read_input_tokens").and_then(Value::as_u64) {
            self.cache_read = v;
            self.seen = true;
        }
        if let Some(v) = u.get("cache_creation_input_tokens").and_then(Value::as_u64) {
            self.cache_write = v;
            self.seen = true;
        }
        if let Some(v) = u.get("output_tokens").and_then(Value::as_u64) {
            self.output = v;
            self.seen = true;
        }
        if let Some(v) = u
            .get("output_tokens_details")
            .and_then(|d| d.get("thinking_tokens"))
            .and_then(Value::as_u64)
        {
            self.reasoning = v;
            self.seen = true;
        }
    }

    fn to_usage(&self) -> Option<Usage> {
        if !self.seen {
            return None;
        }
        let usage = Usage {
            input_tokens: self
                .raw_input
                .saturating_add(self.cache_read)
                .saturating_add(self.cache_write),
            output_tokens: self.output,
            reasoning_tokens: self.reasoning,
            cache_read_tokens: self.cache_read,
            cache_write_tokens: self.cache_write,
        };
        (!usage.is_empty()).then_some(usage)
    }
}

/// Stateful per-turn decoder for Claude Code's `--output-format stream-json`
/// with `--include-partial-messages`.
pub(crate) struct EventDecoder {
    last_emitted_session_id: Option<String>,
    message_end_emitted: bool,
    request_usage: PendingRequestUsage,
    native_tool_ids: HashSet<String>,
}

impl EventDecoder {
    pub(crate) fn new(last_emitted_session_id: Option<String>) -> Self {
        Self {
            last_emitted_session_id,
            message_end_emitted: false,
            request_usage: PendingRequestUsage::default(),
            native_tool_ids: HashSet::new(),
        }
    }

    pub(crate) fn last_emitted_session_id(&self) -> Option<&str> {
        self.last_emitted_session_id.as_deref()
    }

    pub(crate) fn decode_line(&mut self, raw: &[u8]) -> Result<DecodedLine, TransportError> {
        let trimmed = trim_ascii_whitespace(raw);
        if trimmed.is_empty() {
            return Ok(DecodedLine::Continue {
                events: Vec::new(),
                session_id: None,
            });
        }

        let value: Value = serde_json::from_slice(trimmed).map_err(|err| {
            let preview_len = trimmed.len().min(MAX_ERROR_PREVIEW_BYTES);
            let preview = String::from_utf8_lossy(&trimmed[..preview_len]);
            TransportError::Protocol(format!("invalid Claude Code JSON line: {err}: {preview}"))
        })?;

        let msg_type = value.get("type").and_then(Value::as_str).unwrap_or("");
        match msg_type {
            "system" => Ok(self.decode_system(&value)),
            "stream_event" => self.decode_stream_event(&value),
            // Partial messages (`--include-partial-messages`) already emit every
            // block via `stream_event`; ignore `assistant` snapshots to avoid duplicates.
            "assistant" => Ok(DecodedLine::Continue {
                events: Vec::new(),
                session_id: None,
            }),
            "user" => Ok(DecodedLine::Continue {
                events: decode_user_native_results(&value, &mut self.native_tool_ids),
                session_id: None,
            }),
            "rate_limit_event" => Ok(self.decode_rate_limit(&value)),
            "control_response" => {
                if let Some(control::ControlResponse::Error {
                    request_id,
                    message,
                }) = control::parse_control_response(&value)
                {
                    log::debug!("Claude Code control_response error for {request_id}: {message}");
                }
                Ok(DecodedLine::Continue {
                    events: Vec::new(),
                    session_id: None,
                })
            }
            "result" => Ok(self.decode_result(&value)),
            _ => Ok(DecodedLine::Continue {
                events: Vec::new(),
                session_id: None,
            }),
        }
    }

    fn maybe_record_session_id(
        &mut self,
        value: &Value,
        events: &mut Vec<TransportEvent>,
    ) -> Option<String> {
        let id = value
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        if self.last_emitted_session_id.as_deref() != Some(id) {
            self.last_emitted_session_id = Some(id.to_string());
            events.push(TransportEvent::ExternalSessionId(id.to_string()));
        }
        Some(id.to_string())
    }

    fn decode_system(&mut self, value: &Value) -> DecodedLine {
        let mut events = Vec::new();
        let subtype = value.get("subtype").and_then(Value::as_str).unwrap_or("");
        let session_id = if subtype == "init" {
            self.maybe_record_session_id(value, &mut events)
        } else {
            None
        };
        DecodedLine::Continue { events, session_id }
    }

    fn decode_stream_event(&mut self, value: &Value) -> Result<DecodedLine, TransportError> {
        if let Some(parent) = value.get("parent_tool_use_id")
            && !parent.is_null()
        {
            return Ok(DecodedLine::Continue {
                events: Vec::new(),
                session_id: None,
            });
        }

        let Some(event) = value.get("event") else {
            return Ok(DecodedLine::Continue {
                events: Vec::new(),
                session_id: None,
            });
        };

        let mut events = Vec::new();
        let event_type = event.get("type").and_then(Value::as_str).unwrap_or("");
        match event_type {
            "message_start" => {
                self.message_end_emitted = false;
                self.request_usage = PendingRequestUsage::default();
                if let Some(u) = event.get("message").and_then(|m| m.get("usage")) {
                    self.request_usage.update_from_value(u);
                }
                let model = event
                    .get("message")
                    .and_then(|m| m.get("model"))
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                events.push(TransportEvent::Stream(StreamEvent::MessageStart { model }));
                // Publish even an initial snapshot: cancellation can precede the first delta.
                if let Some(usage) = self.request_usage.to_usage() {
                    events.push(TransportEvent::Stream(StreamEvent::Usage(usage)));
                }
            }
            "content_block_start" => {
                decode_block_start(event, &mut events, &mut self.native_tool_ids)
            }
            "content_block_delta" => decode_block_delta(event, &mut events),
            "message_delta" => {
                if let Some(u) = event.get("usage") {
                    self.request_usage.update_from_value(u);
                    if let Some(usage) = self.request_usage.to_usage() {
                        events.push(TransportEvent::Stream(StreamEvent::Usage(usage)));
                    }
                }
                if let Some(sr) = event
                    .get("delta")
                    .and_then(|d| d.get("stop_reason"))
                    .and_then(Value::as_str)
                {
                    let stop = map_stop_reason(sr);
                    self.message_end_emitted = true;
                    events.push(TransportEvent::Stream(StreamEvent::MessageEnd { stop }));
                }
            }
            "message_stop" => {
                if !self.message_end_emitted {
                    self.message_end_emitted = true;
                    events.push(TransportEvent::Stream(StreamEvent::MessageEnd {
                        stop: StopReason::EndTurn,
                    }));
                }
            }
            "error" => {
                let msg = event
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .or_else(|| event.get("message").and_then(Value::as_str))
                    .unwrap_or("Claude Code stream error");
                return Err(TransportError::Remote(msg.to_string()));
            }
            _ => {}
        }

        Ok(DecodedLine::Continue {
            events,
            session_id: None,
        })
    }

    fn decode_rate_limit(&self, value: &Value) -> DecodedLine {
        let windows = parse_rate_windows(value);
        let events = if windows.is_empty() {
            Vec::new()
        } else {
            vec![TransportEvent::RateLimit(windows)]
        };
        DecodedLine::Continue {
            events,
            session_id: None,
        }
    }

    fn decode_result(&mut self, value: &Value) -> DecodedLine {
        let mut events = Vec::new();
        let session_id = self.maybe_record_session_id(value, &mut events);

        let is_error = value
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let subtype = value.get("subtype").and_then(Value::as_str).unwrap_or("");

        let usage = parse_result_usage(value);
        if is_error || subtype.starts_with("error_") {
            if !usage.is_empty() {
                events.push(TransportEvent::TurnUsage(usage));
            }
            let message = extract_result_error(value, subtype);
            return DecodedLine::TurnError {
                events,
                error: TransportError::Remote(message),
                session_id,
            };
        }

        let stop = value
            .get("stop_reason")
            .and_then(Value::as_str)
            .map(map_stop_reason)
            .unwrap_or(StopReason::EndTurn);
        events.push(TransportEvent::TurnEnd { stop, usage });

        DecodedLine::TurnFinished { events, session_id }
    }
}

fn block_index(event: &Value) -> u32 {
    event
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|i| u32::try_from(i).ok())
        .unwrap_or(0)
}

fn decode_block_start(
    event: &Value,
    events: &mut Vec<TransportEvent>,
    native_tool_ids: &mut HashSet<String>,
) {
    let index = block_index(event);
    let Some(cb) = event.get("content_block") else {
        return;
    };
    match cb.get("type").and_then(Value::as_str) {
        Some("text") => {
            if let Some(text) = cb.get("text").and_then(Value::as_str)
                && !text.is_empty()
            {
                events.push(TransportEvent::Stream(StreamEvent::TextDelta {
                    text: text.to_string(),
                }));
            }
        }
        Some("thinking") => {
            if let Some(thinking) = cb.get("thinking").and_then(Value::as_str)
                && !thinking.is_empty()
            {
                events.push(TransportEvent::Stream(StreamEvent::ReasoningDelta {
                    text: thinking.to_string(),
                }));
            }
            if let Some(sig) = cb.get("signature").and_then(Value::as_str)
                && !sig.is_empty()
            {
                events.push(TransportEvent::Stream(StreamEvent::ReasoningSignature {
                    signature: sig.to_string(),
                    kind: None,
                }));
            }
        }
        Some("redacted_thinking") => {
            if let Some(data) = cb.get("data").and_then(Value::as_str)
                && !data.is_empty()
            {
                events.push(TransportEvent::Stream(StreamEvent::ReasoningSignature {
                    signature: data.to_string(),
                    kind: Some("redacted_thinking".to_string()),
                }));
            }
        }
        Some("tool_use" | "server_tool_use") => {
            let id = cb
                .get("id")
                .and_then(Value::as_str)
                .map(CallId::new)
                .unwrap_or_else(CallId::generate);
            let raw_name = cb.get("name").and_then(Value::as_str).unwrap_or_default();
            let is_server = cb.get("type").and_then(Value::as_str) == Some("server_tool_use");
            if is_server || !is_mcp_tool_name(raw_name) {
                native_tool_ids.insert(id.as_str().to_string());
            }
            let name = strip_mcp_prefix(raw_name);
            events.push(TransportEvent::Stream(StreamEvent::ToolCallStart {
                index,
                id,
                name,
            }));
        }
        Some("web_search_tool_result") => {
            if let Some(id) = cb.get("tool_use_id").and_then(Value::as_str)
                && native_tool_ids.remove(id)
            {
                let content = cb.get("content");
                let is_error = content.and_then(|c| c.get("type")).and_then(Value::as_str)
                    == Some("web_search_tool_result_error");
                events.push(TransportEvent::NativeToolResult {
                    call_id: CallId::new(id),
                    output: extract_tool_result_text(content),
                    is_error,
                });
            }
        }
        _ => {}
    }
}

fn decode_block_delta(event: &Value, events: &mut Vec<TransportEvent>) {
    let index = block_index(event);
    let Some(delta) = event.get("delta") else {
        return;
    };
    match delta.get("type").and_then(Value::as_str) {
        Some("text_delta") => {
            if let Some(text) = delta.get("text").and_then(Value::as_str)
                && !text.is_empty()
            {
                events.push(TransportEvent::Stream(StreamEvent::TextDelta {
                    text: text.to_string(),
                }));
            }
        }
        Some("thinking_delta") => {
            if let Some(thinking) = delta.get("thinking").and_then(Value::as_str)
                && !thinking.is_empty()
            {
                events.push(TransportEvent::Stream(StreamEvent::ReasoningDelta {
                    text: thinking.to_string(),
                }));
            }
        }
        Some("signature_delta") => {
            if let Some(sig) = delta.get("signature").and_then(Value::as_str)
                && !sig.is_empty()
            {
                events.push(TransportEvent::Stream(StreamEvent::ReasoningSignature {
                    signature: sig.to_string(),
                    kind: None,
                }));
            }
        }
        Some("input_json_delta") => {
            if let Some(partial) = delta.get("partial_json").and_then(Value::as_str)
                && !partial.is_empty()
            {
                events.push(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
                    index,
                    delta: partial.to_string(),
                }));
            }
        }
        _ => {}
    }
}

fn trim_ascii_whitespace(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |i| i + 1);
    &bytes[start..end]
}
