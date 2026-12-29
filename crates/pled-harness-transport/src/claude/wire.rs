//! Wire helpers for Claude Code stream-json input encoding and `result` /
//! `rate_limit_event` payload extraction.

use pled_harness_types::{StopReason, Usage};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{MCP_SERVER_NAME, RateWindow, UserInput};

/// Encode a `UserInput` (plus optional non-resumed conversation seed) as one
/// `stream-json` user line (without trailing newline).
///
/// Seed strategy: when a fresh session carries `spec.seed`, we prepend the
/// summary as a leading text block on the first real user message instead of
/// spending a separate LLM turn (avoids an extra round-trip, token spend, and
/// any unintended tool calls on a summary-only turn).
pub(crate) fn encode_user_message(
    input: &UserInput,
    seed: Option<&str>,
) -> Result<String, serde_json::Error> {
    let mut blocks: Vec<Value> = Vec::new();

    if let Some(summary) = seed.map(str::trim).filter(|s| !s.is_empty()) {
        blocks.push(json!({
            "type": "text",
            "text": format!("Summary of the conversation so far:\n\n{summary}"),
        }));
    }

    if !input.text.is_empty() || (blocks.is_empty() && input.images.is_empty()) {
        blocks.push(json!({
            "type": "text",
            "text": input.text,
        }));
    }

    for img in &input.images {
        blocks.push(json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": img.media_type,
                "data": img.data_base64,
            }
        }));
    }

    #[derive(Serialize)]
    struct UserEnvelope<'a> {
        #[serde(rename = "type")]
        kind: &'static str,
        message: UserMessage<'a>,
    }

    #[derive(Serialize)]
    struct UserMessage<'a> {
        role: &'static str,
        content: &'a [Value],
    }

    serde_json::to_string(&UserEnvelope {
        kind: "user",
        message: UserMessage {
            role: "user",
            content: &blocks,
        },
    })
}

/// Strip the `mcp__<MCP_SERVER_NAME>__` wire prefix from a Claude Code tool name.
pub(crate) fn strip_mcp_prefix(name: &str) -> String {
    let prefix = format!("mcp__{MCP_SERVER_NAME}__");
    name.strip_prefix(&prefix).unwrap_or(name).to_string()
}

/// Whether `name` belongs to Pled Harness's MCP server (`mcp__p__*`).
pub(crate) fn is_mcp_tool_name(name: &str) -> bool {
    let prefix = format!("mcp__{MCP_SERVER_NAME}__");
    name.starts_with(&prefix)
}

/// Extract readable text from a `tool_result` or `web_search_tool_result` `content` field.
pub(crate) fn extract_tool_result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                if let Some(text) = item.get("text").and_then(Value::as_str) {
                    return (!text.is_empty()).then(|| text.to_string());
                }
                if let Some(url) = item.get("url").and_then(Value::as_str) {
                    let title = item.get("title").and_then(Value::as_str).unwrap_or("");
                    return if title.is_empty() {
                        Some(url.to_string())
                    } else {
                        Some(format!("- [{title}]({url})"))
                    };
                }
                None
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::Object(map)) => {
            if map.get("type").and_then(Value::as_str) == Some("web_search_tool_result_error") {
                let code = map
                    .get("error_code")
                    .or_else(|| map.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                format!("web search error: {code}")
            } else {
                Value::Object(map.clone()).to_string()
            }
        }
        _ => String::new(),
    }
}

/// Extract [`TransportEvent::NativeToolResult`] items for tracked native calls from a `user` line.
pub(crate) fn decode_user_native_results(
    value: &Value,
    native_tool_ids: &mut std::collections::HashSet<String>,
) -> Vec<crate::TransportEvent> {
    if value
        .get("parent_tool_use_id")
        .is_some_and(|parent| !parent.is_null())
    {
        return Vec::new();
    }
    let Some(items) = value
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut events = Vec::new();
    for block in items {
        if block.get("type").and_then(Value::as_str) != Some("tool_result") {
            continue;
        }
        let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
            continue;
        };
        if native_tool_ids.remove(id) {
            events.push(crate::TransportEvent::NativeToolResult {
                call_id: pled_harness_types::CallId::new(id),
                output: extract_tool_result_text(block.get("content")),
                is_error: block
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
    }
    events
}

pub(crate) fn map_stop_reason(raw: &str) -> StopReason {
    match raw {
        "end_turn" | "stop_sequence" => StopReason::EndTurn,
        "tool_use" => StopReason::ToolUse,
        "max_tokens" => StopReason::MaxTokens,
        "refusal" | "content_filter" => StopReason::ContentFilter,
        other => StopReason::Other(other.to_string()),
    }
}

/// Extract per-turn usage from a `result` event following Pled Harness's convention:
/// `Usage::input_tokens` is the WHOLE prompt (uncached + cache_read + cache_write).
pub(crate) fn parse_result_usage(value: &Value) -> Usage {
    if let Some(u) = value.get("usage") {
        let raw_input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
        let cache_read = u
            .get("cache_read_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_write = u
            .get("cache_creation_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
        let reasoning = u
            .get("output_tokens_details")
            .and_then(|d| d.get("thinking_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);

        return Usage {
            input_tokens: raw_input
                .saturating_add(cache_read)
                .saturating_add(cache_write),
            output_tokens: output,
            reasoning_tokens: reasoning,
            cache_read_tokens: cache_read,
            cache_write_tokens: cache_write,
        };
    }

    // Fallback: sum per-turn `model_usage_since_last_result` if `usage` is absent.
    let mut total = Usage::default();
    if let Some(map) = value
        .get("model_usage_since_last_result")
        .and_then(Value::as_object)
    {
        for entry in map.values() {
            let raw_in = entry
                .get("inputTokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cache_read = entry
                .get("cacheReadInputTokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cache_write = entry
                .get("cacheCreationInputTokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let output = entry
                .get("outputTokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let reasoning = entry
                .get("thinkingTokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            total += Usage {
                input_tokens: raw_in
                    .saturating_add(cache_read)
                    .saturating_add(cache_write),
                output_tokens: output,
                reasoning_tokens: reasoning,
                cache_read_tokens: cache_read,
                cache_write_tokens: cache_write,
            };
        }
    }
    total
}

pub(crate) fn parse_rate_windows(value: &Value) -> Vec<RateWindow> {
    let Some(info) = value.get("rate_limit_info") else {
        return Vec::new();
    };
    let mut windows = Vec::new();

    if let Some(unified) = info.get("unifiedWindows").and_then(Value::as_object) {
        for (id, entry) in unified {
            if let Some(utilization) = entry.get("utilization").and_then(Value::as_f64) {
                let resets_at = entry.get("resetsAt").and_then(Value::as_i64);
                windows.push(RateWindow {
                    id: id.clone(),
                    utilization,
                    resets_at,
                });
            }
        }
        windows.sort_by(|a, b| a.id.cmp(&b.id));
    }

    if windows.is_empty()
        && let Some(id) = info.get("rateLimitType").and_then(Value::as_str)
        && let Some(utilization) = info.get("utilization").and_then(Value::as_f64)
    {
        let resets_at = info.get("resetsAt").and_then(Value::as_i64);
        windows.push(RateWindow {
            id: id.to_string(),
            utilization,
            resets_at,
        });
    }

    windows
}

pub(crate) fn extract_result_error(value: &Value, subtype: &str) -> String {
    if let Some(arr) = value.get("errors").and_then(Value::as_array) {
        let msgs: Vec<&str> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !msgs.is_empty() {
            return msgs.join("; ");
        }
    }

    for key in ["result", "error"] {
        if let Some(text) = value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return text.to_string();
        }
    }

    if !subtype.is_empty() {
        subtype.to_string()
    } else {
        "Claude Code reported an error result".to_string()
    }
}
