//! ACP JSON-RPC wire payloads and translation to Pled Harness [`TransportEvent`]s.

use pled_harness_types::{CallId, StopReason, StreamEvent, Usage};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::antigravity::models::AcpAvailableModel;
use crate::launcher::cli_path;
use crate::{MCP_SERVER_NAME, SessionSpec, TransportError, TransportEvent, UserInput};

/// JSON-RPC error code for Method Not Found.
pub(crate) const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC error code for ACP Authentication Required.
pub(crate) const ACP_ERR_AUTH_REQUIRED: i64 = -32000;
/// JSON-RPC error code for ACP Request Cancelled.
pub(crate) const ACP_ERR_REQUEST_CANCELLED: i64 = -32800;

/// Parsed fields we care about from a `session/new` response.
#[derive(Clone, Debug)]
pub(crate) struct NewSessionParsed {
    pub session_id: String,
    pub current_model_id: Option<String>,
    pub available_models: Vec<AcpAvailableModel>,
    pub has_model_config_option: bool,
    pub has_thought_level_config_option: bool,
}

/// One permission option from `session/request_permission`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PermissionOption {
    pub option_id: String,
    #[serde(default)]
    pub kind: String,
}

/// Token usage object inside `session/prompt` response.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcpPromptUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_read_tokens: Option<u64>,
    #[serde(default)]
    pub cached_write_tokens: Option<u64>,
    #[serde(default)]
    pub thought_tokens: Option<u64>,
    #[serde(default)]
    pub total_tokens: u64,
}

/// Strip the prefix agy attaches to tools served by our MCP server `p`.
///
/// Observed live on agy 1.5.24: `mcp_<server>_<tool>` (e.g. `mcp_p_read_file`).
/// Also accepts double-underscore `mcp__p__<tool>` for compatibility.
pub(crate) fn strip_mcp_p_prefix(name: &str) -> Option<&str> {
    let double = format!("mcp__{MCP_SERVER_NAME}__");
    if let Some(rest) = name.strip_prefix(&double) {
        return (!rest.is_empty()).then_some(rest);
    }
    let single = format!("mcp_{MCP_SERVER_NAME}_");
    if let Some(rest) = name.strip_prefix(&single) {
        return (!rest.is_empty()).then_some(rest);
    }
    None
}

/// Whether a `session/request_permission` tool call should be auto-approved.
///
/// Only tools belonging to our MCP server `p` are allowed. When `allowed_tools`
/// is non-empty, the unprefixed name must also appear in that list.
pub(crate) fn is_tool_permitted(tool_name: &str, allowed_tools: &[String]) -> bool {
    let Some(unprefixed) = strip_mcp_p_prefix(tool_name) else {
        return false;
    };
    allowed_tools.is_empty() || allowed_tools.iter().any(|t| t == unprefixed)
}

/// Build the JSON-RPC `result` object for `session/request_permission`.
///
/// Prefers `allow_once` (falling back to `allow_always`) when allowing, and
/// `reject_once` (falling back to `reject_always`) when rejecting; falls back
/// to `cancelled` if no matching option was offered.
pub(crate) fn build_permission_response(options: &[PermissionOption], allow: bool) -> Value {
    let preferred: &[&str] = if allow {
        &["allow_once", "allow_always"]
    } else {
        &["reject_once", "reject_always"]
    };
    let chosen = preferred.iter().find_map(|wanted| {
        options
            .iter()
            .find(|opt| opt.kind == *wanted)
            .map(|opt| opt.option_id.as_str())
    });
    match chosen {
        Some(option_id) => json!({
            "outcome": {
                "outcome": "selected",
                "optionId": option_id,
            }
        }),
        None => json!({
            "outcome": {
                "outcome": "cancelled",
            }
        }),
    }
}

/// Build `initialize` request parameters.
pub(crate) fn build_initialize_params() -> Value {
    json!({
        "protocolVersion": 1,
        "clientCapabilities": {},
        "clientInfo": {
            "name": "pled",
            "version": env!("CARGO_PKG_VERSION"),
        }
    })
}

/// Build `session/new` request parameters from a [`SessionSpec`].
pub(crate) fn build_new_session_params(spec: &SessionSpec) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("cwd".to_string(), json!(cli_path(&spec.cwd)));
    map.insert("mcpServers".to_string(), build_mcp_servers(spec));
    if !spec.system.dynamic.is_empty() {
        map.insert(
            "_meta".to_string(),
            json!({
                "antigravity": {
                    "systemPrompt": {
                        "append": spec.system.dynamic,
                    }
                }
            }),
        );
    }
    Value::Object(map)
}

/// Build `session/load` request parameters to resume an existing session.
pub(crate) fn build_load_session_params(session_id: &str, spec: &SessionSpec) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("sessionId".to_string(), json!(session_id));
    map.insert("cwd".to_string(), json!(cli_path(&spec.cwd)));
    map.insert("mcpServers".to_string(), build_mcp_servers(spec));
    if !spec.system.dynamic.is_empty() {
        map.insert(
            "_meta".to_string(),
            json!({
                "antigravity": {
                    "systemPrompt": {
                        "append": spec.system.dynamic,
                    }
                }
            }),
        );
    }
    Value::Object(map)
}

fn build_mcp_servers(spec: &SessionSpec) -> Value {
    if spec.mcp.command.as_os_str().is_empty() {
        return json!([]);
    }
    json!([{
        "name": MCP_SERVER_NAME,
        "command": cli_path(&spec.mcp.command),
        "args": spec.mcp.args,
        "env": [],
    }])
}

/// Parse `session/new` response into structured metadata.
pub(crate) fn parse_new_session_response(
    result: &Value,
) -> Result<NewSessionParsed, TransportError> {
    let session_id = result
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            TransportError::Protocol("session/new response missing sessionId".to_string())
        })?
        .to_string();

    let models_obj = result.get("models");
    let current_model_id = models_obj
        .and_then(|m| m.get("currentModelId"))
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let available_models = models_obj
        .and_then(|m| m.get("availableModels"))
        .and_then(|v| serde_json::from_value::<Vec<AcpAvailableModel>>(v.clone()).ok())
        .unwrap_or_default();

    let (has_model_config_option, has_thought_level_config_option) =
        parse_config_option_flags(result);

    Ok(NewSessionParsed {
        session_id,
        current_model_id,
        available_models,
        has_model_config_option,
        has_thought_level_config_option,
    })
}

/// Detect whether `configOptions` includes `model` and `thought_level`.
pub(crate) fn parse_config_option_flags(result: &Value) -> (bool, bool) {
    let Some(opts) = result.get("configOptions").and_then(Value::as_array) else {
        return (false, false);
    };
    let mut has_model = false;
    let mut has_thought = false;
    for opt in opts {
        if let Some(id) = opt.get("id").and_then(Value::as_str) {
            if id == "model" {
                has_model = true;
            } else if id == "thought_level" {
                has_thought = true;
            }
        }
    }
    (has_model, has_thought)
}

/// Build ACP `prompt` content blocks from a [`UserInput`] and an optional first-turn seed.
///
/// When `seed` is present (fresh session after compaction or model switch), it
/// is prepended to the user text inside a `<context>…</context>` block.
pub(crate) fn build_prompt_blocks(input: &UserInput, seed: Option<&str>) -> Vec<Value> {
    let mut blocks = Vec::with_capacity(1 + input.images.len());
    let text = match seed.filter(|s| !s.is_empty()) {
        Some(seed_text) if input.text.is_empty() => seed_text.to_string(),
        Some(seed_text) => format!("<context>\n{seed_text}\n</context>\n\n{}", input.text),
        None => input.text.clone(),
    };
    if !text.is_empty() || input.images.is_empty() {
        blocks.push(json!({
            "type": "text",
            "text": text,
        }));
    }
    for img in &input.images {
        blocks.push(json!({
            "type": "image",
            "data": img.data_base64,
            "mimeType": img.media_type,
        }));
    }
    blocks
}

/// Map a `session/update` notification's `update` payload to zero or more [`TransportEvent`]s.
///
/// Returns an empty vector for non-stream informational updates (`available_commands_update`,
/// `config_option_update`, `session_info_update`, `tool_call_update`, etc.).
pub(crate) fn map_session_update(update: &Value, tool_index: &mut u32) -> Vec<TransportEvent> {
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
        "tool_call" => {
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
            let name = strip_mcp_p_prefix(raw_name).unwrap_or(raw_name).to_string();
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
            events
        }
        "usage_update" => {
            let Some(used) = update.get("used").and_then(Value::as_u64) else {
                return Vec::new();
            };
            if used == 0 {
                return Vec::new();
            }
            vec![TransportEvent::ContextTokens(used)]
        }
        _ => Vec::new(),
    }
}

/// Serialize `rawInput` (falling back to `args`) from an ACP `tool_call` update,
/// stripping agy's synthetic `toolSummary` field so Pled Harness records the real tool arguments.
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
///
/// Per `pled-harness-types::Usage`, `input_tokens` is the whole prompt including
/// cached reads and writes. Live captures on agy 1.5.24 show `inputTokens`
/// excludes `cachedReadTokens`/`cachedWriteTokens` (`inputTokens +
/// cachedReadTokens + cachedWriteTokens + outputTokens == totalTokens`), so
/// we add the cache counts back unless `inputTokens + outputTokens` already
/// equals `totalTokens`.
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

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod protocol_tests;
