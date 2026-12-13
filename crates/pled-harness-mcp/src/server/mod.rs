//! Minimal MCP (Model Context Protocol) server over newline-delimited JSON-RPC 2.0.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

use crate::protocol::{
    JsonRpcNotification, JsonRpcResponse, MCP_PROTOCOL_VERSION, PROTOCOL_VERSION_2024_11_05,
    PROTOCOL_VERSION_2025_06_18,
};

mod types;

#[cfg(test)]
mod server_tests;

pub use types::{
    CancelSignal, Content, MAX_INFLIGHT_CALLS, MAX_LINE_BYTES, McpServerError, ServedTool,
    ServerInfo, ToolCallOutcome, ToolServer,
};

const PROTOCOL_VERSION_2025_03_26: &str = "2025-03-26";
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    PROTOCOL_VERSION_2025_06_18,
    PROTOCOL_VERSION_2025_03_26,
    PROTOCOL_VERSION_2024_11_05,
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum RequestKey {
    Str(String),
    Int(i64),
    Uint(u64),
    Other(String),
}

impl RequestKey {
    fn from_value(id: &Value) -> Self {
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

enum LineReadError {
    Closed,
    Overflow,
    Io(std::io::Error),
}

struct CancelOnDrop(CancellationToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

struct CallGuard {
    key: RequestKey,
    id: Value,
    done_tx: mpsc::Sender<(RequestKey, JsonRpcResponse)>,
    completed: bool,
    _permit: OwnedSemaphorePermit,
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        if !self.completed {
            let err = JsonRpcResponse::error(self.id.clone(), -32603, "internal tool panic");
            let _ = self.done_tx.try_send((self.key.clone(), err));
        }
    }
}

/// Serves MCP JSON-RPC 2.0 requests over newline-delimited `reader`/`writer` until EOF or error.
pub async fn serve<R, W>(
    reader: R,
    mut writer: W,
    server: Arc<dyn ToolServer>,
    info: ServerInfo,
) -> Result<(), McpServerError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buf_reader = BufReader::new(reader);
    let mut line_buf = Vec::with_capacity(4096);
    let root_cancel = CancellationToken::new();
    let _cancel_guard = CancelOnDrop(root_cancel.clone());
    let inflight_sem = Arc::new(Semaphore::new(MAX_INFLIGHT_CALLS));
    let mut inflight: HashMap<RequestKey, CancellationToken> = HashMap::new();
    let (done_tx, mut done_rx) = mpsc::channel::<(RequestKey, JsonRpcResponse)>(MAX_INFLIGHT_CALLS);

    loop {
        tokio::select! {
            Some((key, resp)) = done_rx.recv() => {
                inflight.remove(&key);
                write_response(&mut writer, &resp).await?;
            }
            read_res = read_capped_line(&mut buf_reader, &mut line_buf, MAX_LINE_BYTES) => {
                match read_res {
                    Ok(()) => {
                        let line = match std::str::from_utf8(&line_buf) {
                            Ok(s) => s.trim(),
                            Err(err) => {
                                let resp = JsonRpcResponse::error(
                                    Value::Null,
                                    -32700,
                                    format!("Parse error: invalid UTF-8: {err}"),
                                );
                                write_response(&mut writer, &resp).await?;
                                continue;
                            }
                        };
                        if line.is_empty() {
                            continue;
                        }
                        if let Some(resp) = handle_line(
                            line,
                            &server,
                            &info,
                            &root_cancel,
                            &inflight_sem,
                            &mut inflight,
                            &done_tx,
                        ) {
                            write_response(&mut writer, &resp).await?;
                        }
                    }
                    Err(LineReadError::Closed) => {
                        root_cancel.cancel();
                        return Ok(());
                    }
                    Err(LineReadError::Overflow) => {
                        root_cancel.cancel();
                        let resp = JsonRpcResponse::error(
                            Value::Null,
                            -32600,
                            format!("line exceeds {MAX_LINE_BYTES} byte limit"),
                        );
                        let _ = write_response(&mut writer, &resp).await;
                        return Err(McpServerError::LineTooLong {
                            max_bytes: MAX_LINE_BYTES,
                        });
                    }
                    Err(LineReadError::Io(err)) => {
                        root_cancel.cancel();
                        return Err(McpServerError::Io(err));
                    }
                }
            }
        }
    }
}

fn handle_line(
    line: &str,
    server: &Arc<dyn ToolServer>,
    info: &ServerInfo,
    root_cancel: &CancellationToken,
    inflight_sem: &Arc<Semaphore>,
    inflight: &mut HashMap<RequestKey, CancellationToken>,
    done_tx: &mpsc::Sender<(RequestKey, JsonRpcResponse)>,
) -> Option<JsonRpcResponse> {
    let val: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(err) => {
            return Some(JsonRpcResponse::error(
                Value::Null,
                -32700,
                format!("Parse error: {err}"),
            ));
        }
    };

    let Some(obj) = val.as_object() else {
        return Some(JsonRpcResponse::error(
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
        return Some(JsonRpcResponse::error(
            valid_id.unwrap_or(Value::Null),
            -32600,
            "Invalid Request: jsonrpc must be \"2.0\"",
        ));
    }

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return Some(JsonRpcResponse::error(
            valid_id.unwrap_or(Value::Null),
            -32600,
            "Invalid Request: missing method",
        ));
    };

    match raw_id {
        None => {
            if let Ok(notif) = serde_json::from_value::<JsonRpcNotification>(val.clone()) {
                handle_notification(&notif, inflight);
            }
            None
        }
        Some(Value::Null) if method.starts_with("notifications/") => {
            if let Ok(notif) = serde_json::from_value::<JsonRpcNotification>(val.clone()) {
                handle_notification(&notif, inflight);
            }
            None
        }
        Some(_) => {
            let Some(req_id) = valid_id else {
                return Some(JsonRpcResponse::error(
                    Value::Null,
                    -32600,
                    "Invalid Request: id must be a string or number",
                ));
            };
            handle_request(
                req_id,
                method,
                obj.get("params"),
                server,
                info,
                root_cancel,
                inflight_sem,
                inflight,
                done_tx,
            )
        }
    }
}

fn handle_notification(
    notif: &JsonRpcNotification,
    inflight: &HashMap<RequestKey, CancellationToken>,
) {
    match notif.method.as_str() {
        "notifications/initialized" => {}
        "notifications/cancelled" => {
            let req_id = notif
                .params
                .as_ref()
                .and_then(|p| p.get("requestId"))
                .filter(|v| !v.is_null());
            if let Some(id_val) = req_id {
                let key = RequestKey::from_value(id_val);
                if let Some(token) = inflight.get(&key) {
                    token.cancel();
                }
            }
        }
        other => {
            log::debug!("[MCP server] ignoring notification: {other}");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_request(
    req_id: Value,
    method: &str,
    params: Option<&Value>,
    server: &Arc<dyn ToolServer>,
    info: &ServerInfo,
    root_cancel: &CancellationToken,
    inflight_sem: &Arc<Semaphore>,
    inflight: &mut HashMap<RequestKey, CancellationToken>,
    done_tx: &mpsc::Sender<(RequestKey, JsonRpcResponse)>,
) -> Option<JsonRpcResponse> {
    match method {
        "initialize" => {
            if let Err(err) = validate_optional_object_params(params) {
                return Some(JsonRpcResponse::error(req_id, -32602, err));
            }
            let client_version = params
                .and_then(|p| p.get("protocolVersion"))
                .and_then(Value::as_str);
            let negotiated = match client_version {
                Some(v) if SUPPORTED_PROTOCOL_VERSIONS.contains(&v) => v,
                _ => MCP_PROTOCOL_VERSION,
            };
            Some(JsonRpcResponse::success(
                req_id,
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
            ))
        }
        "ping" => {
            if let Err(err) = validate_optional_object_params(params) {
                return Some(JsonRpcResponse::error(req_id, -32602, err));
            }
            Some(JsonRpcResponse::success(req_id, serde_json::json!({})))
        }
        "tools/list" => {
            if let Err(err) = validate_optional_object_params(params) {
                return Some(JsonRpcResponse::error(req_id, -32602, err));
            }
            let tools = server.tools();
            Some(JsonRpcResponse::success(
                req_id,
                serde_json::json!({ "tools": tools }),
            ))
        }
        "tools/call" => {
            let Some(obj) = params.and_then(Value::as_object) else {
                return Some(JsonRpcResponse::error(
                    req_id,
                    -32602,
                    "Invalid params: expected object",
                ));
            };
            let Some(name) = obj.get("name").and_then(Value::as_str) else {
                return Some(JsonRpcResponse::error(
                    req_id,
                    -32602,
                    "Invalid params: missing tool name",
                ));
            };
            let arguments = obj
                .get("arguments")
                .cloned()
                .filter(|v| !v.is_null())
                .unwrap_or_else(|| serde_json::json!({}));

            let key = RequestKey::from_value(&req_id);
            if inflight.contains_key(&key) {
                return Some(JsonRpcResponse::error(
                    req_id,
                    -32600,
                    "Invalid Request: duplicate in-flight request id",
                ));
            }

            let Ok(permit) = Arc::clone(inflight_sem).try_acquire_owned() else {
                return Some(JsonRpcResponse::error(
                    req_id,
                    -32000,
                    format!("too many concurrent tool calls (limit {MAX_INFLIGHT_CALLS})"),
                ));
            };

            let call_cancel = root_cancel.child_token();
            inflight.insert(key.clone(), call_cancel.clone());

            let server = Arc::clone(server);
            let tool_name = name.to_string();
            let done_tx = done_tx.clone();
            tokio::spawn(async move {
                let mut guard = CallGuard {
                    key: key.clone(),
                    id: req_id.clone(),
                    done_tx: done_tx.clone(),
                    completed: false,
                    _permit: permit,
                };
                let outcome = server.call(&tool_name, arguments, call_cancel).await;
                let resp = match serde_json::to_value(outcome) {
                    Ok(val) => JsonRpcResponse::success(req_id, val),
                    Err(err) => JsonRpcResponse::error(
                        req_id,
                        -32603,
                        format!("serialization error: {err}"),
                    ),
                };
                guard.completed = true;
                let _ = done_tx.send((key, resp)).await;
            });
            None
        }
        _ => Some(JsonRpcResponse::error(
            req_id,
            -32601,
            format!("Method not found: {method}"),
        )),
    }
}

fn validate_optional_object_params(params: Option<&Value>) -> Result<(), &'static str> {
    match params {
        None | Some(Value::Null) | Some(Value::Object(_)) => Ok(()),
        Some(_) => Err("Invalid params: expected object"),
    }
}

async fn read_capped_line<R>(
    reader: &mut R,
    line: &mut Vec<u8>,
    max_bytes: usize,
) -> Result<(), LineReadError>
where
    R: AsyncBufRead + Unpin,
{
    line.clear();
    loop {
        let (consumed, done, overflow) = {
            let available = reader.fill_buf().await.map_err(LineReadError::Io)?;
            if available.is_empty() {
                return if line.is_empty() {
                    Err(LineReadError::Closed)
                } else {
                    Ok(())
                };
            }
            match available.iter().position(|&byte| byte == b'\n') {
                Some(index) => {
                    if line.len().saturating_add(index) > max_bytes {
                        (index + 1, true, true)
                    } else {
                        line.extend_from_slice(&available[..=index]);
                        (index + 1, true, false)
                    }
                }
                None => {
                    let count = available.len();
                    if line.len().saturating_add(count) > max_bytes {
                        (count, true, true)
                    } else {
                        line.extend_from_slice(available);
                        (count, false, false)
                    }
                }
            }
        };
        reader.consume(consumed);
        if overflow {
            return Err(LineReadError::Overflow);
        }
        if done {
            return Ok(());
        }
    }
}

async fn write_response<W>(writer: &mut W, resp: &JsonRpcResponse) -> Result<(), McpServerError>
where
    W: AsyncWrite + Unpin,
{
    let mut encoded = serde_json::to_string(resp)?;
    encoded.push('\n');
    writer.write_all(encoded.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}
