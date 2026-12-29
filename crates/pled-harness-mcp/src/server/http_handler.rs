//! Per-connection HTTP/1.1 request loop and Streamable HTTP SSE `tools/call` handler.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::BufReader;
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::protocol::{JsonRpcNotification, JsonRpcResponse};

use super::dispatch::{
    ParsedMessage, RequestKey, SyncDispatch, encode_tool_outcome, extract_cancelled_request_id,
    handle_sync_request, parse_jsonrpc_message, parse_tools_call_params,
};
use super::http::{
    IDLE_KEEPALIVE_TIMEOUT, InflightGuard, InflightKey, ROUTE_PREFIX, RouteEntry, lock_std,
    random_hex, read_std,
};
use super::http_wire::{
    HttpReadError, HttpRequest, SseWriter, ct_eq, extract_bearer_token, is_allowed_loopback_host,
    is_allowed_origin, read_http_request, write_empty_response, write_json_response,
};
use super::types::MAX_INFLIGHT_CALLS;

pub(super) async fn handle_connection(
    stream: TcpStream,
    port: u16,
    routes: Arc<StdRwLock<HashMap<String, Arc<RouteEntry>>>>,
    shutdown: CancellationToken,
    keepalive_interval: Duration,
) -> io::Result<()> {
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    loop {
        let req = tokio::select! {
            _ = shutdown.cancelled() => return Ok(()),
            res = read_http_request(&mut reader, IDLE_KEEPALIVE_TIMEOUT) => res,
        };
        let req = match req {
            Ok(req) => req,
            Err(HttpReadError::Closed | HttpReadError::IdleTimeout) => return Ok(()),
            Err(HttpReadError::BodyTooLarge) => {
                let _ =
                    write_empty_response(&mut writer, "413 Payload Too Large", &[], false).await;
                return Ok(());
            }
            Err(HttpReadError::HeadersTooLarge | HttpReadError::TooManyHeaders) => {
                let _ = write_empty_response(
                    &mut writer,
                    "431 Request Header Fields Too Large",
                    &[],
                    false,
                )
                .await;
                return Ok(());
            }
            Err(HttpReadError::HeaderTimeout) => {
                let _ = write_empty_response(&mut writer, "408 Request Timeout", &[], false).await;
                return Ok(());
            }
            Err(HttpReadError::BadRequest(reason)) => {
                log::debug!("[HTTP MCP] rejecting bad request: {reason}");
                let _ = write_empty_response(&mut writer, "400 Bad Request", &[], false).await;
                return Ok(());
            }
            Err(HttpReadError::Io(err)) => return Err(err),
        };

        let keep_alive = req.keep_alive();
        let ok = dispatch_http_request(
            reader.get_mut(),
            &mut writer,
            port,
            &routes,
            req,
            keep_alive,
            keepalive_interval,
        )
        .await?;
        if !keep_alive || !ok {
            return Ok(());
        }
    }
}

async fn dispatch_http_request(
    read_half: &mut OwnedReadHalf,
    writer: &mut OwnedWriteHalf,
    port: u16,
    routes: &StdRwLock<HashMap<String, Arc<RouteEntry>>>,
    req: HttpRequest,
    keep_alive: bool,
    keepalive_interval: Duration,
) -> io::Result<bool> {
    let Some(host) = req.header("host") else {
        write_empty_response(writer, "403 Forbidden", &[], false).await?;
        return Ok(false);
    };
    if !is_allowed_loopback_host(host, port) || !is_allowed_origin(req.header("origin")) {
        write_empty_response(writer, "403 Forbidden", &[], false).await?;
        return Ok(false);
    }

    let Some(route_id) = req.path.strip_prefix(ROUTE_PREFIX) else {
        write_empty_response(writer, "404 Not Found", &[], keep_alive).await?;
        return Ok(true);
    };
    if route_id.is_empty() || route_id.contains('/') {
        write_empty_response(writer, "404 Not Found", &[], keep_alive).await?;
        return Ok(true);
    }
    let Some(route) = read_std(routes).get(route_id).cloned() else {
        write_empty_response(writer, "404 Not Found", &[], keep_alive).await?;
        return Ok(true);
    };

    // Return 401 WITHOUT WWW-Authenticate so Go MCP clients do not start OAuth discovery.
    let authorized = req
        .header("authorization")
        .and_then(extract_bearer_token)
        .is_some_and(|tok| ct_eq(tok.as_bytes(), route.bearer_token.as_bytes()));
    if !authorized {
        write_empty_response(writer, "401 Unauthorized", &[], false).await?;
        return Ok(false);
    }

    match req.method.as_str() {
        "GET" => {
            write_empty_response(
                writer,
                "405 Method Not Allowed",
                &[("Allow", "POST, DELETE")],
                keep_alive,
            )
            .await?;
            Ok(true)
        }
        "DELETE" => {
            let sid = req
                .header("mcp-session-id")
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let Some(sid) = sid else {
                write_empty_response(writer, "404 Not Found", &[], keep_alive).await?;
                return Ok(true);
            };
            let removed = lock_std(&route.sessions).remove(sid);
            let status = if removed {
                "204 No Content"
            } else {
                "404 Not Found"
            };
            write_empty_response(writer, status, &[], keep_alive).await?;
            Ok(true)
        }
        "POST" => {
            handle_post(
                read_half,
                writer,
                route,
                req,
                keep_alive,
                keepalive_interval,
            )
            .await
        }
        _ => {
            write_empty_response(
                writer,
                "405 Method Not Allowed",
                &[("Allow", "POST, DELETE")],
                keep_alive,
            )
            .await?;
            Ok(true)
        }
    }
}

async fn handle_post(
    read_half: &mut OwnedReadHalf,
    writer: &mut OwnedWriteHalf,
    route: Arc<RouteEntry>,
    req: HttpRequest,
    keep_alive: bool,
    keepalive_interval: Duration,
) -> io::Result<bool> {
    if !req.is_json_content_type() {
        write_empty_response(writer, "415 Unsupported Media Type", &[], keep_alive).await?;
        return Ok(true);
    }

    let wants_sse = req.wants_sse();
    let req_sid = req
        .header("mcp-session-id")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let body_text = match std::str::from_utf8(&req.body) {
        Ok(s) => s,
        Err(err) => {
            let resp = JsonRpcResponse::error(
                Value::Null,
                -32700,
                format!("Parse error: invalid UTF-8: {err}"),
            );
            return write_rpc_json(writer, &resp, &[], keep_alive).await;
        }
    };

    match parse_jsonrpc_message(body_text) {
        ParsedMessage::ErrorResponse(resp) => write_rpc_json(writer, &resp, &[], keep_alive).await,
        ParsedMessage::Notification(notif) => {
            if let Some(ref sid) = req_sid
                && lock_std(&route.sessions).get_token(sid).is_none()
            {
                write_empty_response(writer, "404 Not Found", &[], keep_alive).await?;
                return Ok(true);
            }
            handle_http_notification(&route, req_sid.as_deref(), &notif);
            write_empty_response(writer, "202 Accepted", &[], keep_alive).await?;
            Ok(true)
        }
        ParsedMessage::Request { id, method, params } => {
            if method == "initialize" {
                let sid = random_hex::<16>();
                lock_std(&route.sessions).insert(sid.clone(), &route.cancel);
                let resp = match handle_sync_request(
                    &id,
                    &method,
                    params.as_ref(),
                    route.server.as_ref(),
                    &route.info,
                ) {
                    SyncDispatch::Responded(r) => *r,
                    SyncDispatch::ToolsCall | SyncDispatch::UnknownMethod => {
                        JsonRpcResponse::error(id, -32603, "internal dispatch error")
                    }
                };
                return write_rpc_json(writer, &resp, &[("Mcp-Session-Id", &sid)], keep_alive)
                    .await;
            }

            let session_cancel = if let Some(ref sid) = req_sid {
                let Some(tok) = lock_std(&route.sessions).get_token(sid) else {
                    write_empty_response(writer, "404 Not Found", &[], keep_alive).await?;
                    return Ok(true);
                };
                tok
            } else {
                route.cancel.clone()
            };

            let extra: Vec<(&str, &str)> = req_sid
                .as_deref()
                .map(|s| vec![("Mcp-Session-Id", s)])
                .unwrap_or_default();

            match handle_sync_request(
                &id,
                &method,
                params.as_ref(),
                route.server.as_ref(),
                &route.info,
            ) {
                SyncDispatch::Responded(resp) => {
                    write_rpc_json(writer, &resp, &extra, keep_alive).await
                }
                SyncDispatch::UnknownMethod => {
                    let resp =
                        JsonRpcResponse::error(id, -32601, format!("Method not found: {method}"));
                    write_rpc_json(writer, &resp, &extra, keep_alive).await
                }
                SyncDispatch::ToolsCall => {
                    handle_tools_call(
                        read_half,
                        writer,
                        route,
                        id,
                        params.as_ref(),
                        req_sid,
                        session_cancel,
                        wants_sse,
                        keep_alive,
                        keepalive_interval,
                    )
                    .await
                }
            }
        }
    }
}

fn handle_http_notification(
    route: &RouteEntry,
    session_id: Option<&str>,
    notif: &JsonRpcNotification,
) {
    if let Some(key) = extract_cancelled_request_id(notif) {
        route.cancel_inflight(session_id, &key);
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_tools_call(
    read_half: &mut OwnedReadHalf,
    writer: &mut OwnedWriteHalf,
    route: Arc<RouteEntry>,
    req_id: Value,
    params: Option<&Value>,
    session_id: Option<String>,
    session_cancel: CancellationToken,
    wants_sse: bool,
    keep_alive: bool,
    keepalive_interval: Duration,
) -> io::Result<bool> {
    let extra: Vec<(&str, &str)> = session_id
        .as_deref()
        .map(|s| vec![("Mcp-Session-Id", s)])
        .unwrap_or_default();

    let parsed = match parse_tools_call_params(params) {
        Ok(p) => p,
        Err(err) => {
            let resp = JsonRpcResponse::error(req_id, -32602, err);
            return write_rpc_json(writer, &resp, &extra, keep_alive).await;
        }
    };

    let Ok(permit) = Arc::clone(&route.inflight_sem).try_acquire_owned() else {
        let resp = JsonRpcResponse::error(
            req_id,
            -32000,
            format!("too many concurrent tool calls (limit {MAX_INFLIGHT_CALLS})"),
        );
        return write_rpc_json(writer, &resp, &extra, keep_alive).await;
    };

    let inflight_key: InflightKey = (session_id.clone(), RequestKey::from_value(&req_id));
    let call_cancel = session_cancel.child_token();
    let duplicate = {
        let mut inflight = lock_std(&route.inflight);
        if inflight.contains_key(&inflight_key) {
            true
        } else {
            inflight.insert(inflight_key.clone(), call_cancel.clone());
            false
        }
    };
    if duplicate {
        let resp = JsonRpcResponse::error(
            req_id,
            -32600,
            "Invalid Request: duplicate in-flight request id",
        );
        return write_rpc_json(writer, &resp, &extra, keep_alive).await;
    }

    let _guard = InflightGuard {
        route: Arc::clone(&route),
        key: inflight_key,
        _permit: permit,
    };

    let server = Arc::clone(&route.server);
    let task_cancel = call_cancel.clone();
    let mut call_handle = tokio::spawn(async move {
        server
            .call(&parsed.name, parsed.arguments, task_cancel)
            .await
    });

    if !wants_sse {
        let resp = tokio::select! {
            res = &mut call_handle => join_to_response(req_id, res),
            _ = wait_for_client_disconnect(read_half) => {
                call_cancel.cancel();
                return Ok(false);
            }
        };
        return write_rpc_json(writer, &resp, &extra, keep_alive).await;
    }

    let mut sse = SseWriter::start(writer, &extra, keep_alive).await?;
    let mut ticker = tokio::time::interval(keepalive_interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // Consume the immediate first tick so keepalives fire only after a full interval.
    ticker.tick().await;
    let mut progress_step: u64 = 0;

    let resp = loop {
        tokio::select! {
            res = &mut call_handle => break join_to_response(req_id, res),
            _ = wait_for_client_disconnect(read_half) => {
                call_cancel.cancel();
                return Ok(false);
            }
            _ = ticker.tick() => {
                if sse.write_comment("keepalive").await.is_err() {
                    call_cancel.cancel();
                    return Ok(false);
                }
                if let Some(ref token) = parsed.progress_token {
                    progress_step = progress_step.saturating_add(1);
                    let progress = json!({
                        "jsonrpc": "2.0",
                        "method": "notifications/progress",
                        "params": {
                            "progressToken": token,
                            "progress": progress_step,
                        }
                    });
                    if let Ok(bytes) = serde_json::to_vec(&progress)
                        && sse.write_event("message", &bytes).await.is_err()
                    {
                        call_cancel.cancel();
                        return Ok(false);
                    }
                }
            }
        }
    };

    let bytes = serde_json::to_vec(&resp).unwrap_or_default();
    if sse.write_event("message", &bytes).await.is_err() {
        return Ok(false);
    }
    if sse.finish().await.is_err() {
        return Ok(false);
    }
    Ok(true)
}

async fn write_rpc_json(
    writer: &mut OwnedWriteHalf,
    resp: &JsonRpcResponse,
    extra_headers: &[(&str, &str)],
    keep_alive: bool,
) -> io::Result<bool> {
    let bytes = serde_json::to_vec(resp).unwrap_or_default();
    write_json_response(writer, "200 OK", &bytes, extra_headers, keep_alive).await?;
    Ok(true)
}

fn join_to_response(
    req_id: Value,
    res: Result<super::types::ToolCallOutcome, tokio::task::JoinError>,
) -> JsonRpcResponse {
    match res {
        Ok(outcome) => encode_tool_outcome(req_id, outcome),
        Err(_) => JsonRpcResponse::error(req_id, -32603, "internal tool panic"),
    }
}

async fn wait_for_client_disconnect(read_half: &mut OwnedReadHalf) {
    let mut byte = [0u8; 1];
    loop {
        match read_half.peek(&mut byte).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                // Client sent extra pipelined bytes; avoid busy-looping or false cancel.
                std::future::pending::<()>().await;
            }
        }
    }
}
