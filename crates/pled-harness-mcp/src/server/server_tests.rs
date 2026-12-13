use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Notify;

use super::{
    CancelSignal, Content, MAX_INFLIGHT_CALLS, MAX_LINE_BYTES, McpServerError, ServedTool,
    ServerInfo, ToolCallOutcome, ToolServer, serve,
};
use crate::protocol::{MCP_PROTOCOL_VERSION, PROTOCOL_VERSION_2024_11_05};

struct DummyServer {
    tools: Vec<ServedTool>,
    concurrent_gate: Arc<Notify>,
    first_entered: Arc<AtomicBool>,
    slow_entered: Notify,
    cancelled_seen: Notify,
    was_cancelled: Arc<AtomicBool>,
}

impl DummyServer {
    fn new(tools: Vec<ServedTool>) -> Self {
        Self {
            tools,
            concurrent_gate: Arc::new(Notify::new()),
            first_entered: Arc::new(AtomicBool::new(false)),
            slow_entered: Notify::new(),
            cancelled_seen: Notify::new(),
            was_cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[async_trait]
impl ToolServer for DummyServer {
    fn tools(&self) -> Vec<ServedTool> {
        self.tools.clone()
    }

    async fn call(&self, name: &str, arguments: Value, cancel: CancelSignal) -> ToolCallOutcome {
        match name {
            "echo" => {
                let msg = arguments
                    .get("msg")
                    .and_then(Value::as_str)
                    .unwrap_or("empty");
                ToolCallOutcome::text(format!("echo: {msg}"))
            }
            "img" => ToolCallOutcome {
                content: vec![
                    Content::text("caption"),
                    Content::image("AQID", "image/png"),
                ],
                is_error: false,
            },
            "fail" => ToolCallOutcome::error("boom"),
            "concurrent_a" => {
                self.first_entered.store(true, Ordering::SeqCst);
                self.concurrent_gate.notified().await;
                ToolCallOutcome::text("a_done")
            }
            "concurrent_b" => {
                while !self.first_entered.load(Ordering::SeqCst) {
                    tokio::task::yield_now().await;
                }
                self.concurrent_gate.notify_one();
                ToolCallOutcome::text("b_done")
            }
            "slow" => {
                self.slow_entered.notify_one();
                tokio::select! {
                    _ = cancel.cancelled() => {
                        self.was_cancelled.store(true, Ordering::SeqCst);
                        self.cancelled_seen.notify_one();
                        ToolCallOutcome::error("cancelled")
                    }
                    _ = tokio::time::sleep(Duration::from_secs(30)) => {
                        ToolCallOutcome::text("finished")
                    }
                }
            }
            other => ToolCallOutcome::error(format!("unknown tool: {other}")),
        }
    }
}

type TestClientHandle = (
    tokio::io::WriteHalf<tokio::io::DuplexStream>,
    BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    tokio::task::JoinHandle<Result<(), McpServerError>>,
);

fn spawn_test_server(server: Arc<dyn ToolServer>) -> TestClientHandle {
    let (client_io, server_io) = tokio::io::duplex(64 * 1024);
    let (srv_read, srv_write) = tokio::io::split(server_io);
    let (cli_read, cli_write) = tokio::io::split(client_io);

    let handle = tokio::spawn(async move {
        serve(
            srv_read,
            srv_write,
            server,
            ServerInfo::new("pled-test", "0.1.0"),
        )
        .await
    });

    (cli_write, BufReader::new(cli_read), handle)
}

async fn send_json(w: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>, val: Value) {
    let mut line = serde_json::to_string(&val).expect("serialize");
    line.push('\n');
    w.write_all(line.as_bytes()).await.expect("write");
    w.flush().await.expect("flush");
}

async fn recv_json(r: &mut BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>) -> Value {
    let mut line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(5), r.read_line(&mut line))
        .await
        .expect("timed out waiting for server line")
        .expect("read line");
    assert!(n > 0, "unexpected EOF from server");
    serde_json::from_str(&line).expect("parse json response")
}

#[tokio::test]
async fn init_handshake_negotiates_version_and_capabilities() {
    let server = Arc::new(DummyServer::new(Vec::new()));
    let (mut w, mut r, handle) = spawn_test_server(server);

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION_2024_11_05,
                "capabilities": {},
                "clientInfo": { "name": "cli", "version": "1.0" }
            }
        }),
    )
    .await;

    let resp = recv_json(&mut r).await;
    assert_eq!(resp["id"], 1);
    assert_eq!(
        resp["result"]["protocolVersion"],
        PROTOCOL_VERSION_2024_11_05
    );
    assert_eq!(
        resp["result"]["capabilities"],
        json!({ "tools": { "listChanged": false } })
    );
    assert_eq!(
        resp["result"]["serverInfo"],
        json!({ "name": "pled-test", "version": "0.1.0" })
    );

    // Unsupported version falls back to ours.
    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": "init-2",
            "method": "initialize",
            "params": { "protocolVersion": "1999-01-01" }
        }),
    )
    .await;
    let resp2 = recv_json(&mut r).await;
    assert_eq!(resp2["id"], "init-2");
    assert_eq!(resp2["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

    send_json(
        &mut w,
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    send_json(
        &mut w,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }),
    )
    .await;
    let ping_resp = recv_json(&mut r).await;
    assert_eq!(ping_resp["id"], 3);
    assert_eq!(ping_resp["result"], json!({}));

    let _ = w.shutdown().await;
    drop(w);
    handle.await.expect("join").expect("serve ok");
}

#[tokio::test]
async fn tools_list_emits_meta_and_accepts_cursor() {
    let tools = vec![
        ServedTool {
            name: "read".to_string(),
            description: "Read a file".to_string(),
            input_schema: json!({ "type": "object" }),
            meta: Some(json!({ "antigravity/alwaysLoad": true })),
        },
        ServedTool {
            name: "plain".to_string(),
            description: "No meta".to_string(),
            input_schema: json!({ "type": "object" }),
            meta: None,
        },
    ];
    let server = Arc::new(DummyServer::new(tools));
    let (mut w, mut r, handle) = spawn_test_server(server);

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": { "cursor": "page-1" }
        }),
    )
    .await;

    let resp = recv_json(&mut r).await;
    let listed = resp["result"]["tools"].as_array().expect("tools array");
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["name"], "read");
    assert_eq!(listed[0]["_meta"]["antigravity/alwaysLoad"], true);
    assert_eq!(listed[1]["name"], "plain");
    assert!(listed[1].get("_meta").is_none());

    let _ = w.shutdown().await;
    drop(w);
    handle.await.expect("join").expect("serve ok");
}

#[tokio::test]
async fn tools_call_supports_text_image_and_error() {
    let server = Arc::new(DummyServer::new(Vec::new()));
    let (mut w, mut r, handle) = spawn_test_server(server);

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "echo", "arguments": { "msg": "hi" } }
        }),
    )
    .await;
    let text_resp = recv_json(&mut r).await;
    assert_eq!(text_resp["result"]["isError"], false);
    assert_eq!(
        text_resp["result"]["content"],
        json!([{ "type": "text", "text": "echo: hi" }])
    );

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "img" }
        }),
    )
    .await;
    let img_resp = recv_json(&mut r).await;
    assert_eq!(img_resp["result"]["isError"], false);
    assert_eq!(
        img_resp["result"]["content"],
        json!([
            { "type": "text", "text": "caption" },
            { "type": "image", "data": "AQID", "mimeType": "image/png" }
        ])
    );

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "fail" }
        }),
    )
    .await;
    let err_resp = recv_json(&mut r).await;
    assert_eq!(err_resp["result"]["isError"], true);
    assert_eq!(
        err_resp["result"]["content"],
        json!([{ "type": "text", "text": "boom" }])
    );

    let _ = w.shutdown().await;
    drop(w);
    handle.await.expect("join").expect("serve ok");
}

#[tokio::test]
async fn concurrent_tools_call_run_in_parallel() {
    let server = Arc::new(DummyServer::new(Vec::new()));
    let (mut w, mut r, handle) = spawn_test_server(server);

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": { "name": "concurrent_a" }
        }),
    )
    .await;
    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": { "name": "concurrent_b" }
        }),
    )
    .await;

    let mut responses = [recv_json(&mut r).await, recv_json(&mut r).await];
    responses.sort_by_key(|v| v["id"].as_u64().unwrap_or(0));
    assert_eq!(responses[0]["id"], 10);
    assert_eq!(responses[0]["result"]["content"][0]["text"], "a_done");
    assert_eq!(responses[1]["id"], 11);
    assert_eq!(responses[1]["result"]["content"][0]["text"], "b_done");

    let _ = w.shutdown().await;
    drop(w);
    handle.await.expect("join").expect("serve ok");
}

#[tokio::test]
async fn notifications_cancelled_cancels_matching_inflight_call() {
    let server = Arc::new(DummyServer::new(Vec::new()));
    let was_cancelled = Arc::clone(&server.was_cancelled);
    let (mut w, mut r, handle) = spawn_test_server(server);

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": "call-slow",
            "method": "tools/call",
            "params": { "name": "slow" }
        }),
    )
    .await;

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled",
            "params": { "requestId": "call-slow", "reason": "user aborted" }
        }),
    )
    .await;

    let resp = recv_json(&mut r).await;
    assert_eq!(resp["id"], "call-slow");
    assert_eq!(resp["result"]["isError"], true);
    assert_eq!(resp["result"]["content"][0]["text"], "cancelled");
    assert!(was_cancelled.load(Ordering::SeqCst));

    let _ = w.shutdown().await;
    drop(w);
    handle.await.expect("join").expect("serve ok");
}

#[tokio::test]
async fn unknown_method_and_parse_error_return_jsonrpc_errors() {
    let server = Arc::new(DummyServer::new(Vec::new()));
    let (mut w, mut r, handle) = spawn_test_server(server);

    send_json(
        &mut w,
        json!({ "jsonrpc": "2.0", "id": 7, "method": "nope/unknown" }),
    )
    .await;
    let unknown_resp = recv_json(&mut r).await;
    assert_eq!(unknown_resp["id"], 7);
    assert_eq!(unknown_resp["error"]["code"], -32601);

    w.write_all(b"{not valid json\n").await.expect("write");
    w.flush().await.expect("flush");
    let parse_resp = recv_json(&mut r).await;
    assert_eq!(parse_resp["id"], Value::Null);
    assert_eq!(parse_resp["error"]["code"], -32700);

    // Unknown notification must not produce a response.
    send_json(
        &mut w,
        json!({ "jsonrpc": "2.0", "method": "notifications/unknown" }),
    )
    .await;
    send_json(
        &mut w,
        json!({ "jsonrpc": "2.0", "id": 8, "method": "ping" }),
    )
    .await;
    let ping_resp = recv_json(&mut r).await;
    assert_eq!(ping_resp["id"], 8);

    let _ = w.shutdown().await;
    drop(w);
    handle.await.expect("join").expect("serve ok");
}

#[tokio::test]
async fn oversized_line_returns_error_and_cancels_inflight() {
    let server = Arc::new(DummyServer::new(Vec::new()));
    let was_cancelled = Arc::clone(&server.was_cancelled);
    let (mut w, mut r, handle) = spawn_test_server(server.clone());

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "slow" }
        }),
    )
    .await;

    server.slow_entered.notified().await;
    let mut huge = vec![b'x'; MAX_LINE_BYTES + 1];
    huge.push(b'\n');
    w.write_all(&huge).await.expect("write oversized");
    w.flush().await.expect("flush");

    let err = handle
        .await
        .expect("join")
        .expect_err("oversized line must fail");
    assert!(matches!(
        err,
        McpServerError::LineTooLong {
            max_bytes: MAX_LINE_BYTES
        }
    ));

    let err_resp = recv_json(&mut r).await;
    assert_eq!(err_resp["error"]["code"], -32600);

    tokio::time::timeout(Duration::from_secs(60), server.cancelled_seen.notified())
        .await
        .expect("in-flight call was not cancelled");
    assert!(was_cancelled.load(Ordering::SeqCst));
}

#[tokio::test]
async fn eof_ends_loop_and_cancels_inflight_calls() {
    let server = Arc::new(DummyServer::new(Vec::new()));
    let was_cancelled = Arc::clone(&server.was_cancelled);
    let (mut w, _r, handle) = spawn_test_server(server.clone());

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "slow" }
        }),
    )
    .await;

    server.slow_entered.notified().await;
    let _ = w.shutdown().await;
    drop(w);

    handle.await.expect("join").expect("serve ok on EOF");
    tokio::time::timeout(Duration::from_secs(60), server.cancelled_seen.notified())
        .await
        .expect("in-flight call was not cancelled");
    assert!(was_cancelled.load(Ordering::SeqCst));
}

#[tokio::test]
async fn inflight_cap_rejects_excess_calls() {
    let server = Arc::new(DummyServer::new(Vec::new()));
    let (mut w, mut r, handle) = spawn_test_server(server);

    for i in 0..MAX_INFLIGHT_CALLS {
        send_json(
            &mut w,
            json!({
                "jsonrpc": "2.0",
                "id": i as u64,
                "method": "tools/call",
                "params": { "name": "slow" }
            }),
        )
        .await;
    }

    send_json(
        &mut w,
        json!({
            "jsonrpc": "2.0",
            "id": 9999,
            "method": "tools/call",
            "params": { "name": "echo", "arguments": { "msg": "overflow" } }
        }),
    )
    .await;

    let overflow_resp = recv_json(&mut r).await;
    assert_eq!(overflow_resp["id"], 9999);
    assert_eq!(overflow_resp["error"]["code"], -32000);

    let _ = w.shutdown().await;
    drop(w);
    handle.await.expect("join").expect("serve ok");
}
