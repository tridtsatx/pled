//! Minimal MCP (Model Context Protocol) server over stdio JSON-RPC 2.0 and Streamable HTTP/1.1.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

use crate::protocol::{JsonRpcNotification, JsonRpcResponse};

mod dispatch;
pub mod http;
mod http_handler;
mod http_wire;
mod types;

#[cfg(test)]
mod http_tests;
#[cfg(test)]
mod server_tests;

use dispatch::{
    ParsedMessage, RequestKey, SyncDispatch, encode_tool_outcome, extract_cancelled_request_id,
    handle_sync_request, parse_jsonrpc_message, parse_tools_call_params,
};

pub use http::{
    HttpMcpHub, HttpMcpRouteGuard, MAX_HTTP_CONNS, MAX_ROUTES, MAX_SESSIONS_PER_ROUTE,
    SSE_KEEPALIVE_INTERVAL,
};
pub use http_wire::{MAX_HTTP_BODY_BYTES, MAX_HTTP_HEADER_BYTES, MAX_HTTP_HEADERS};
pub use types::{
    CancelSignal, Content, MAX_INFLIGHT_CALLS, MAX_LINE_BYTES, McpServerError, ServedTool,
    ServerInfo, ToolCallOutcome, ToolServer,
};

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
    match parse_jsonrpc_message(line) {
        ParsedMessage::ErrorResponse(resp) => Some(resp),
        ParsedMessage::Notification(notif) => {
            handle_notification(&notif, inflight);
            None
        }
        ParsedMessage::Request { id, method, params } => handle_request(
            id,
            &method,
            params.as_ref(),
            server,
            info,
            root_cancel,
            inflight_sem,
            inflight,
            done_tx,
        ),
    }
}

fn handle_notification(
    notif: &JsonRpcNotification,
    inflight: &HashMap<RequestKey, CancellationToken>,
) {
    match notif.method.as_str() {
        "notifications/initialized" => {}
        "notifications/cancelled" => {
            if let Some(key) = extract_cancelled_request_id(notif)
                && let Some(token) = inflight.get(&key)
            {
                token.cancel();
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
    match handle_sync_request(&req_id, method, params, server.as_ref(), info) {
        SyncDispatch::Responded(resp) => Some(*resp),
        SyncDispatch::UnknownMethod => Some(JsonRpcResponse::error(
            req_id,
            -32601,
            format!("Method not found: {method}"),
        )),
        SyncDispatch::ToolsCall => {
            let parsed = match parse_tools_call_params(params) {
                Ok(parsed) => parsed,
                Err(err) => return Some(JsonRpcResponse::error(req_id, -32602, err)),
            };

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
            let done_tx = done_tx.clone();
            tokio::spawn(async move {
                let mut guard = CallGuard {
                    key: key.clone(),
                    id: req_id.clone(),
                    done_tx: done_tx.clone(),
                    completed: false,
                    _permit: permit,
                };
                let outcome = server
                    .call(&parsed.name, parsed.arguments, call_cancel)
                    .await;
                let resp = encode_tool_outcome(req_id, outcome);
                guard.completed = true;
                let _ = done_tx.send((key, resp)).await;
            });
            None
        }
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
