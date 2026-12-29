//! ACP `session/update` and `session/prompt` response mapping to [`TransportEvent`].

use std::collections::HashSet;

use pled_harness_types::{CallId, StopReason, StreamEvent, Usage};
use serde_json::Value;

use crate::antigravity::protocol::{AcpPromptUsage, strip_mcp_p_prefix};
use crate::{TransportError, TransportEvent};

/// Map a `session/update` notification's `update` payload to zero or more [`TransportEvent`]s.
pub(crate) fn map_session_update(
    update: &Value,
    tool_index: &mut u32,
    native_tool_ids: &mut HashSet<String>,
) -> Vec<TransportEvent> {
    let Some(kind) = update.get("sessionUpdate").and_then(Value::as_str) else {
        return Vec::new();
    };
    match kind {
        "agent_message_chunk" => match extract_text_chunk(update) {
            Some(text) if !text.is_empty() => {
                vec![TransportEvent::Stream(StreamEvent::TextDelta { text })]
            }
            _ => Vec::new(),
        },
        "agent_thought_chunk" => match extract_text_chunk(update) {
            Some(text) if !text.is_empty() => {
                vec![TransportEvent::Stream(StreamEvent::ReasoningDelta { text })]
            }
            _ => Vec::new(),
        },
        "tool_call" => map_tool_call_update(update, tool_index, native_tool_ids),
        "tool_call_update" => map_tool_status_update(update, native_tool_ids),
        "usage_update" => {
            let mut events = Vec::new();
            if let Some(used) = update
                .get("used")
                .and_then(Value::as_u64)
                .filter(|&u| u > 0)
            {
                events.push(TransportEvent::ContextTokens(used));
            }
            if let Some(size) = update
                .get("size")
                .and_then(Value::as_u64)
                .filter(|&s| s >= 1 && s <= u32::MAX as u64)
            {
                events.push(TransportEvent::ContextWindow(size as u32));
            }
            events
        }
        _ => Vec::new(),
    }
}

fn terminal_native_result(update: &Value, call_id: &str, status: &str) -> Option<TransportEvent> {
    matches!(status, "completed" | "failed" | "cancelled").then(|| {
        TransportEvent::NativeToolResult {
            call_id: CallId::new(call_id),
            output: extract_acp_tool_output(update, status),
            is_error: status != "completed",
        }
    })
}

fn map_tool_call_update(
    update: &Value,
    tool_index: &mut u32,
    native_tool_ids: &mut HashSet<String>,
) -> Vec<TransportEvent> {
    let call_id = update
        .get("toolCallId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let raw_name = update
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| update.get("title").and_then(Value::as_str))
        .unwrap_or("tool");
    let unprefixed = strip_mcp_p_prefix(raw_name);
    let is_mcp = unprefixed.is_some();
    let name = unprefixed.unwrap_or(raw_name).to_string();
    let index = *tool_index;
    *tool_index = tool_index.saturating_add(1);
    let mut events = vec![TransportEvent::Stream(StreamEvent::ToolCallStart {
        index,
        id: CallId::new(call_id),
        name,
    })];
    if let Some(delta) = extract_tool_args_json(update) {
        events.push(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index,
            delta,
        }));
    }
    if !is_mcp && !call_id.is_empty() {
        let status = update
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if let Some(res) = terminal_native_result(update, call_id, status) {
            native_tool_ids.remove(call_id);
            events.push(res);
        } else {
            native_tool_ids.insert(call_id.to_string());
        }
    }
    events
}

fn map_tool_status_update(
    update: &Value,
    native_tool_ids: &mut HashSet<String>,
) -> Vec<TransportEvent> {
    let call_id = update
        .get("toolCallId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let status = update
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if matches!(status, "completed" | "failed" | "cancelled") && native_tool_ids.remove(call_id) {
        terminal_native_result(update, call_id, status)
            .into_iter()
            .collect()
    } else {
        Vec::new()
    }
}

fn extract_tool_args_json(update: &Value) -> Option<String> {
    let raw = update.get("rawInput").filter(|v| !v.is_null());
    let args = update.get("args").filter(|v| !v.is_null());
    let chosen = match (raw, args) {
        (Some(Value::Object(r)), Some(Value::Object(a))) if r.is_empty() && !a.is_empty() => {
            Value::Object(a.clone())
        }
        (Some(r), _) => r.clone(),
        (None, Some(a)) => a.clone(),
        (None, None) => return None,
    };
    let cleaned = match chosen {
        Value::Object(mut map) => {
            map.remove("toolSummary");
            Value::Object(map)
        }
        other => other,
    };
    serde_json::to_string(&cleaned).ok()
}

fn extract_text_chunk(update: &Value) -> Option<String> {
    let content = update.get("content")?;
    if content.get("type").and_then(Value::as_str) != Some("text") {
        return None;
    }
    content
        .get("text")
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

/// Convert ACP `PromptResponse.usage` to Pled Harness [`Usage`].
pub(crate) fn map_prompt_usage(raw: &AcpPromptUsage) -> Usage {
    let cache_read = raw.cached_read_tokens.unwrap_or(0);
    let cache_write = raw.cached_write_tokens.unwrap_or(0);
    let cache_total = cache_read.saturating_add(cache_write);
    let input_tokens = if raw.total_tokens > 0
        && raw.input_tokens.saturating_add(raw.output_tokens) == raw.total_tokens
        && raw.input_tokens >= cache_total
    {
        raw.input_tokens
    } else {
        raw.input_tokens.saturating_add(cache_total)
    };
    Usage {
        input_tokens,
        output_tokens: raw.output_tokens,
        reasoning_tokens: raw.thought_tokens.unwrap_or(0),
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
    }
}

/// Map an ACP `stopReason` string to Pled Harness [`StopReason`].
pub(crate) fn map_stop_reason(raw: &str) -> StopReason {
    match raw {
        "end_turn" => StopReason::EndTurn,
        "max_tokens" => StopReason::MaxTokens,
        "refusal" => StopReason::ContentFilter,
        other => StopReason::Other(other.to_string()),
    }
}

/// Map a `session/prompt` JSON-RPC `result` to [`TransportEvent::TurnEnd`].
pub(crate) fn map_prompt_response(result: &Value) -> Result<TransportEvent, TransportError> {
    let stop_str = result
        .get("stopReason")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            TransportError::Protocol("session/prompt response missing stopReason".to_string())
        })?;
    let stop = map_stop_reason(stop_str);

    let usage = match result.get("usage").filter(|v| v.is_object()) {
        Some(v) => {
            let parsed: AcpPromptUsage = serde_json::from_value(v.clone()).map_err(|err| {
                TransportError::Protocol(format!("invalid session/prompt usage: {err}"))
            })?;
            map_prompt_usage(&parsed)
        }
        None => Usage::default(),
    };

    Ok(TransportEvent::TurnEnd { stop, usage })
}

pub(crate) fn extract_acp_tool_output(update: &Value, status: &str) -> String {
    if let Some(items) = update.get("content").and_then(Value::as_array) {
        let texts: Vec<&str> = items
            .iter()
            .filter_map(|item| {
                item.get("content")
                    .and_then(|c| c.get("text"))
                    .and_then(Value::as_str)
                    .or_else(|| item.get("text").and_then(Value::as_str))
            })
            .filter(|s| !s.is_empty())
            .collect();
        if !texts.is_empty() {
            return texts.join("\n");
        }
    }
    if let Some(raw) = update.get("rawOutput").filter(|v| !v.is_null()) {
        let rendered = match raw {
            Value::String(s) => s.clone(),
            Value::Object(map) => ["summary", "result", "text", "output", "error"]
                .iter()
                .find_map(|key| map.get(*key).and_then(Value::as_str))
                .map(ToString::to_string)
                .unwrap_or_else(|| {
                    if !map.is_empty() {
                        serde_json::to_string(raw).unwrap_or_default()
                    } else {
                        String::new()
                    }
                }),
            _ => serde_json::to_string(raw).unwrap_or_default(),
        };
        if !rendered.is_empty() {
            return rendered;
        }
    }
    if status != "completed" {
        status.to_string()
    } else {
        String::new()
    }
}
