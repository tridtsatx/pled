//! ACP JSON-RPC wire payloads and capability parsing.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::antigravity::args::AgyVersion;
use crate::antigravity::models::AcpAvailableModel;
use crate::launcher::cli_path;
use crate::{MCP_SERVER_NAME, SessionSpec, TransportError, UserInput};

/// JSON-RPC error code for Method Not Found.
pub(crate) const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC error code for ACP Authentication Required.
pub(crate) const ACP_ERR_AUTH_REQUIRED: i64 = -32000;
/// JSON-RPC error code for ACP Session Not Found.
pub(crate) const ACP_ERR_SESSION_NOT_FOUND: i64 = -32002;
/// JSON-RPC error code for ACP Request Cancelled.
pub(crate) const ACP_ERR_REQUEST_CANCELLED: i64 = -32800;

/// Server capabilities parsed from ACP `initialize` response.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AcpCapabilities {
    pub(crate) server_version: Option<AgyVersion>,
    pub(crate) load_session: bool,
    pub(crate) resume_session: bool,
    pub(crate) fork_session: bool,
    pub(crate) close_session: bool,
    pub(crate) mcp_http: bool,
    pub(crate) audio_prompt: bool,
    pub(crate) system_prompt_append: bool,
}

/// Parses ACP `initialize` `result` into [`AcpCapabilities`].
pub(crate) fn parse_initialize_result(result: &Value) -> AcpCapabilities {
    let server_version = result
        .pointer("/agentInfo/version")
        .and_then(Value::as_str)
        .and_then(AgyVersion::parse);
    let caps = result.get("agentCapabilities");
    let load_session = caps
        .and_then(|c| c.get("loadSession").or_else(|| c.get("load_session")))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let session_caps = caps
        .and_then(|c| {
            c.get("sessionCapabilities")
                .or_else(|| c.get("session_capabilities"))
        })
        .and_then(Value::as_object);
    let has_sess_cap = |key: &str| session_caps.is_some_and(|m| m.contains_key(key));
    let mcp_http = caps
        .and_then(|c| {
            c.get("mcpCapabilities")
                .or_else(|| c.get("mcp_capabilities"))
        })
        .and_then(|m| m.get("http"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let audio_prompt = caps
        .and_then(|c| {
            c.get("promptCapabilities")
                .or_else(|| c.get("prompt_capabilities"))
        })
        .and_then(|p| p.get("audio"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let system_prompt_append = caps
        .and_then(|c| c.pointer("/_meta/antigravity/systemPrompt/append"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    AcpCapabilities {
        server_version,
        load_session,
        resume_session: has_sess_cap("resume"),
        fork_session: has_sess_cap("fork"),
        close_session: has_sess_cap("close"),
        mcp_http,
        audio_prompt,
        system_prompt_append,
    }
}

/// Parsed fields extracted from `session/new`, `session/resume`, `session/load`, or `session/fork`.
#[derive(Clone, Debug)]
pub(crate) struct SessionOpenParsed {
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
/// Recognizes `mcp__p__<tool>`, `mcp_p_<tool>`, `p/<tool>`, `p:<tool>`, and
/// `agy >= 1.5.26` conflict-renamed variants `mcp_p_<6..16hex>_<tool>` and
/// `mcp__p_<6..16hex>__<tool>`.
pub(crate) fn strip_mcp_p_prefix(name: &str) -> Option<&str> {
    let double = format!("mcp__{MCP_SERVER_NAME}__");
    if let Some(rest) = name.strip_prefix(&double) {
        return (!rest.is_empty()).then_some(rest);
    }
    let double_renamed_prefix = format!("mcp__{MCP_SERVER_NAME}_");
    if let Some(rest) = name.strip_prefix(&double_renamed_prefix)
        && let Some((hex, tool)) = rest.split_once("__")
        && is_fingerprint_hex(hex)
        && !tool.is_empty()
    {
        return Some(tool);
    }
    let single = format!("mcp_{MCP_SERVER_NAME}_");
    if let Some(rest) = name.strip_prefix(&single) {
        if let Some((hex, tool)) = rest.split_once('_')
            && is_fingerprint_hex(hex)
            && !tool.is_empty()
        {
            return Some(tool);
        }
        return (!rest.is_empty()).then_some(rest);
    }
    let slash = format!("{MCP_SERVER_NAME}/");
    if let Some(rest) = name.strip_prefix(&slash) {
        return (!rest.is_empty()).then_some(rest);
    }
    let colon = format!("{MCP_SERVER_NAME}:");
    if let Some(rest) = name.strip_prefix(&colon) {
        return (!rest.is_empty()).then_some(rest);
    }
    None
}

fn is_fingerprint_hex(s: &str) -> bool {
    (6..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether a `session/request_permission` tool call should be auto-approved.
pub(crate) fn is_tool_permitted(
    tool_name: &str,
    allowed_tools: &[String],
    allow_native_web_search: bool,
) -> bool {
    if allow_native_web_search && tool_name == super::NATIVE_WEB_SEARCH_TOOL {
        return true;
    }
    let Some(unprefixed) = strip_mcp_p_prefix(tool_name) else {
        return false;
    };
    allowed_tools.is_empty() || allowed_tools.iter().any(|t| t == unprefixed)
}

/// Build the JSON-RPC `result` object for `session/request_permission`.
///
/// Always prefers `allow_once` over `allow_always` so `agy` never mutates disk rules.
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

fn build_session_meta(spec: &SessionSpec) -> Value {
    let mut agy = serde_json::Map::new();
    agy.insert("eagerMcpServers".to_string(), json!([MCP_SERVER_NAME]));
    if !spec.system.dynamic.is_empty() {
        agy.insert(
            "systemPrompt".to_string(),
            json!({ "append": spec.system.dynamic }),
        );
    }
    json!({ "antigravity": Value::Object(agy) })
}

/// Build `session/new` request parameters from a [`SessionSpec`].
pub(crate) fn build_new_session_params(spec: &SessionSpec, use_http_mcp: bool) -> Value {
    json!({
        "cwd": cli_path(&spec.cwd),
        "mcpServers": build_mcp_servers(spec, use_http_mcp),
        "_meta": build_session_meta(spec),
    })
}

/// Build `session/resume` request parameters.
pub(crate) fn build_resume_session_params(
    session_id: &str,
    spec: &SessionSpec,
    use_http_mcp: bool,
) -> Value {
    json!({
        "sessionId": session_id,
        "cwd": cli_path(&spec.cwd),
        "mcpServers": build_mcp_servers(spec, use_http_mcp),
        "_meta": build_session_meta(spec),
    })
}

/// Build `session/load` request parameters.
pub(crate) fn build_load_session_params(
    session_id: &str,
    spec: &SessionSpec,
    use_http_mcp: bool,
) -> Value {
    build_resume_session_params(session_id, spec, use_http_mcp)
}

/// Build `session/fork` request parameters.
pub(crate) fn build_fork_session_params(
    parent_session_id: &str,
    spec: &SessionSpec,
    use_http_mcp: bool,
) -> Value {
    build_resume_session_params(parent_session_id, spec, use_http_mcp)
}

fn build_mcp_servers(spec: &SessionSpec, use_http_mcp: bool) -> Value {
    if use_http_mcp && let Some(http) = &spec.mcp.http {
        // ACP `McpServerHttp` requires `headers` as an array of `{name, value}` pairs.
        return json!([{
            "type": "http",
            "name": MCP_SERVER_NAME,
            "url": http.url,
            "headers": [
                {
                    "name": "Authorization",
                    "value": format!("Bearer {}", http.bearer_token),
                }
            ],
        }]);
    }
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

/// Parse `session/new`, `session/resume`, `session/load`, or `session/fork` response.
pub(crate) fn parse_session_open_response(
    result: &Value,
    fallback_session_id: Option<&str>,
) -> Result<SessionOpenParsed, TransportError> {
    let session_id = result
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or(fallback_session_id.filter(|s| !s.is_empty()))
        .ok_or_else(|| {
            TransportError::Protocol("session open response missing sessionId".to_string())
        })?
        .to_string();

    let models_obj = result.get("models");
    let current_model_id = models_obj
        .and_then(|m| m.get("currentModelId"))
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .or_else(|| extract_current_model_option(result));

    let available_models = models_obj
        .and_then(|m| m.get("availableModels"))
        .and_then(|v| serde_json::from_value::<Vec<AcpAvailableModel>>(v.clone()).ok())
        .unwrap_or_default();

    let (has_model_config_option, has_thought_level_config_option) =
        parse_config_option_flags(result);

    Ok(SessionOpenParsed {
        session_id,
        current_model_id,
        available_models,
        has_model_config_option,
        has_thought_level_config_option,
    })
}

fn extract_current_model_option(result: &Value) -> Option<String> {
    let opts = result.get("configOptions").and_then(Value::as_array)?;
    opts.iter().find_map(|opt| {
        (opt.get("id").and_then(Value::as_str) == Some("model"))
            .then(|| opt.get("currentValue").and_then(Value::as_str))
            .flatten()
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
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
pub(crate) fn build_prompt_blocks(input: &UserInput, seed: Option<&str>) -> Vec<Value> {
    let mut blocks = Vec::with_capacity(1 + input.images.len());
    let text = match seed.filter(|s| !s.is_empty()) {
        Some(seed_text) if input.text.is_empty() => seed_text.to_string(),
        Some(seed_text) => format!("<context>\n{seed_text}\n</context>\n\n{}", input.text),
        None => input.text.clone(),
    };
    if !text.is_empty() || input.images.is_empty() {
        blocks.push(json!({ "type": "text", "text": text }));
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

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod protocol_tests;
