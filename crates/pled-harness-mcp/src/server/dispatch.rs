//! Shared JSON-RPC 2.0 MCP message parsing and synchronous request dispatch.

use serde_json::Value;

use crate::protocol::{
    JsonRpcNotification, JsonRpcResponse, MCP_PROTOCOL_VERSION, PROTOCOL_VERSION_2024_11_05,
    PROTOCOL_VERSION_2025_06_18,
};

use super::types::{ServerInfo, ToolCallOutcome, ToolServer};

pub(crate) const PROTOCOL_VERSION_2025_11_25: &str = "2025-11-25";
pub(crate) const PROTOCOL_VERSION_2025_03_26: &str = "2025-03-26";
pub(crate) const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    PROTOCOL_VERSION_2025_11_25,
    PROTOCOL_VERSION_2025_06_18,
    PROTOCOL_VERSION_2025_03_26,
    PROTOCOL_VERSION_2024_11_05,
];

/// Canonical key for tracking in-flight JSON-RPC request ids across string and numeric ids.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RequestKey {
    Str(String),
    Int(i64),
    Uint(u64),
    Other(String),
}

impl RequestKey {
    pub(crate) fn from_value(id: &Value) -> Self {
        match id {
            Value::String(s) => Self::Str(s.clone()),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Self::Int(i)
                } else if let Some(u) = n.as_u64() {
                    Self::Uint(u)
                } else {
                    Self::Other(n.to_string())
                }
            }
            other => Self::Other(other.to_string()),
        }
    }
}

/// Result of parsing and validating one raw JSON-RPC 2.0 message.
pub(crate) enum ParsedMessage {
    Request {
        id: Value,
        method: String,
        params: Option<Value>,
    },
    Notification(JsonRpcNotification),
    ErrorResponse(JsonRpcResponse),
}

/// Validated parameters extracted from a `tools/call` request.
pub(crate) struct ToolsCallParams {
    pub(crate) name: String,
    pub(crate) arguments: Value,
    pub(crate) progress_token: Option<Value>,
}

/// Outcome of dispatching a non-notification JSON-RPC request synchronously.
pub(crate) enum SyncDispatch {
    Responded(Box<JsonRpcResponse>),
    ToolsCall,
    UnknownMethod,
}

/// Parses and validates a single JSON-RPC 2.0 message payload.
pub(crate) fn parse_jsonrpc_message(raw: &str) -> ParsedMessage {
    let val: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(err) => {
            return ParsedMessage::ErrorResponse(JsonRpcResponse::error(
                Value::Null,
                -32700,
                format!("Parse error: {err}"),
            ));
        }
    };

    let Some(obj) = val.as_object() else {
        return ParsedMessage::ErrorResponse(JsonRpcResponse::error(
            Value::Null,
            -32600,
            "Invalid Request: expected JSON object",
        ));
    };

    let raw_id = obj.get("id");
    let valid_id = raw_id.and_then(|v| {
        if v.is_string() || v.is_number() {
            Some(v.clone())
        } else {
            None
        }
    });

    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return ParsedMessage::ErrorResponse(JsonRpcResponse::error(
            valid_id.unwrap_or(Value::Null),
            -32600,
            "Invalid Request: jsonrpc must be \"2.0\"",
        ));
    }

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return ParsedMessage::ErrorResponse(JsonRpcResponse::error(
            valid_id.unwrap_or(Value::Null),
            -32600,
            "Invalid Request: missing method",
        ));
    };

    match raw_id {
        None => ParsedMessage::Notification(JsonRpcNotification {
            jsonrpc: "2.0".to_string(),
            method: method.to_string(),
            params: obj.get("params").cloned(),
        }),
        Some(Value::Null) if method.starts_with("notifications/") => {
            ParsedMessage::Notification(JsonRpcNotification {
                jsonrpc: "2.0".to_string(),
                method: method.to_string(),
                params: obj.get("params").cloned(),
            })
        }
        Some(_) => {
            let Some(req_id) = valid_id else {
                return ParsedMessage::ErrorResponse(JsonRpcResponse::error(
                    Value::Null,
                    -32600,
                    "Invalid Request: id must be a string or number",
                ));
            };
            ParsedMessage::Request {
                id: req_id,
                method: method.to_string(),
                params: obj.get("params").cloned(),
            }
        }
    }
}

/// Picks the negotiated MCP protocol version for an `initialize` request.
pub(crate) fn negotiate_protocol_version(params: Option<&Value>) -> &'static str {
    let client_version = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(Value::as_str);
    match client_version {
        Some(v) => SUPPORTED_PROTOCOL_VERSIONS
            .iter()
            .copied()
            .find(|&supported| supported == v)
            .unwrap_or(MCP_PROTOCOL_VERSION),
        None => MCP_PROTOCOL_VERSION,
    }
}

/// Handles synchronous MCP methods (`initialize`, `ping`, `tools/list`).
pub(crate) fn handle_sync_request(
    req_id: &Value,
    method: &str,
    params: Option<&Value>,
    server: &dyn ToolServer,
    info: &ServerInfo,
) -> SyncDispatch {
    match method {
        "initialize" => {
            if let Err(err) = validate_optional_object_params(params) {
                return SyncDispatch::Responded(Box::new(JsonRpcResponse::error(
                    req_id.clone(),
                    -32602,
                    err,
                )));
            }
            let negotiated = negotiate_protocol_version(params);
            SyncDispatch::Responded(Box::new(JsonRpcResponse::success(
                req_id.clone(),
                serde_json::json!({
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": {
                            "listChanged": false
                        }
                    },
                    "serverInfo": {
                        "name": info.name,
                        "version": info.version,
                    }
                }),
            )))
        }
        "ping" => {
            if let Err(err) = validate_optional_object_params(params) {
                return SyncDispatch::Responded(Box::new(JsonRpcResponse::error(
                    req_id.clone(),
                    -32602,
                    err,
                )));
            }
            SyncDispatch::Responded(Box::new(JsonRpcResponse::success(
                req_id.clone(),
                serde_json::json!({}),
            )))
        }
        "tools/list" => {
            if let Err(err) = validate_optional_object_params(params) {
                return SyncDispatch::Responded(Box::new(JsonRpcResponse::error(
                    req_id.clone(),
                    -32602,
                    err,
                )));
            }
            let tools = server.tools();
            SyncDispatch::Responded(Box::new(JsonRpcResponse::success(
                req_id.clone(),
                serde_json::json!({ "tools": tools }),
            )))
        }
        "tools/call" => SyncDispatch::ToolsCall,
        _ => SyncDispatch::UnknownMethod,
    }
}

/// Validates and extracts `name`, `arguments`, and optional `_meta.progressToken`.
pub(crate) fn parse_tools_call_params(
    params: Option<&Value>,
) -> Result<ToolsCallParams, &'static str> {
    let Some(obj) = params.and_then(Value::as_object) else {
        return Err("Invalid params: expected object");
    };
    let Some(name) = obj.get("name").and_then(Value::as_str) else {
        return Err("Invalid params: missing tool name");
    };
    let arguments = obj
        .get("arguments")
        .cloned()
        .filter(|v| !v.is_null())
        .unwrap_or_else(|| serde_json::json!({}));
    let progress_token = obj
        .get("_meta")
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("progressToken"))
        .filter(|v| v.is_string() || v.is_number())
        .cloned();
    Ok(ToolsCallParams {
        name: name.to_string(),
        arguments,
        progress_token,
    })
}

/// Encodes a [`ToolCallOutcome`] into a JSON-RPC 2.0 response.
pub(crate) fn encode_tool_outcome(req_id: Value, outcome: ToolCallOutcome) -> JsonRpcResponse {
    match serde_json::to_value(outcome) {
        Ok(val) => JsonRpcResponse::success(req_id, val),
        Err(err) => JsonRpcResponse::error(req_id, -32603, format!("serialization error: {err}")),
    }
}

/// Extracts `params.requestId` from a `notifications/cancelled` notification.
pub(crate) fn extract_cancelled_request_id(notif: &JsonRpcNotification) -> Option<RequestKey> {
    if notif.method != "notifications/cancelled" {
        return None;
    }
    let id_val = notif
        .params
        .as_ref()
        .and_then(|p| p.get("requestId"))
        .filter(|v| !v.is_null())?;
    Some(RequestKey::from_value(id_val))
}

fn validate_optional_object_params(params: Option<&Value>) -> Result<(), &'static str> {
    match params {
        None | Some(Value::Null) | Some(Value::Object(_)) => Ok(()),
        Some(_) => Err("Invalid params: expected object"),
    }
}
