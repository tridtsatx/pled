#![cfg(unix)]

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_ipc::{self as ipc, Endpoint};
use pled_harness_mcp::server::{
    CancelSignal, Content, ServedTool, ServerInfo, ToolCallOutcome, ToolServer, serve,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

struct DummyToolServer;

#[async_trait]
impl ToolServer for DummyToolServer {
    fn tools(&self) -> Vec<ServedTool> {
        vec![ServedTool {
            name: "greet".to_string(),
            description: "Greet a user".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"]
            }),
            meta: Some(json!({ "antigravity/alwaysLoad": true })),
        }]
    }

    async fn call(&self, name: &str, arguments: Value, _cancel: CancelSignal) -> ToolCallOutcome {
        match name {
            "greet" => {
                let target = arguments
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("world");
                ToolCallOutcome {
                    content: vec![Content::text(format!("hello, {target}!"))],
                    is_error: false,
                }
            }
            other => ToolCallOutcome::error(format!("unknown tool: {other}")),
        }
    }
}

async fn send_line(stdin: &mut tokio::process::ChildStdin, msg: Value) {
    let mut line = serde_json::to_string(&msg).expect("serialize");
    line.push('\n');
    stdin.write_all(line.as_bytes()).await.expect("write stdin");
    stdin.flush().await.expect("flush stdin");
}

async fn recv_line(stdout: &mut BufReader<tokio::process::ChildStdout>) -> Value {
    let mut line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(5), stdout.read_line(&mut line))
        .await
        .expect("timed out waiting for bridge stdout")
        .expect("read stdout");
    assert!(n > 0, "unexpected EOF on bridge stdout");
    serde_json::from_str(&line).expect("parse bridge json output")
}

#[tokio::test]
async fn mcp_bridge_relays_initialize_list_call_and_exits_zero() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sock_path = dir.path().join("mcp.sock");
    let listener = ipc::bind(&Endpoint::new(&sock_path)).expect("bind unix socket");

    let server_task = tokio::spawn(async move {
        let stream = listener.accept().await.expect("accept");
        let (reader, writer) = stream.into_split();
        serve(
            reader,
            writer,
            Arc::new(DummyToolServer),
            ServerInfo::new("pled-bridge-test", "1.0.0"),
        )
        .await
    });

    let mut child = Command::new(env!("CARGO_BIN_EXE_pled"))
        .args(["mcp-bridge", "--socket"])
        .arg(&sock_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pled mcp-bridge");

    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let mut stdout_reader = BufReader::new(stdout);

    send_line(
        &mut stdin,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test-client", "version": "0.1" }
            }
        }),
    )
    .await;
    let init_resp = recv_line(&mut stdout_reader).await;
    assert_eq!(init_resp["id"], 1);
    assert_eq!(init_resp["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        init_resp["result"]["capabilities"]["tools"]["listChanged"],
        false
    );

    send_line(
        &mut stdin,
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;

    send_line(
        &mut stdin,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    )
    .await;
    let list_resp = recv_line(&mut stdout_reader).await;
    assert_eq!(list_resp["id"], 2);
    let tools = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "greet");
    assert_eq!(tools[0]["_meta"]["antigravity/alwaysLoad"], true);

    send_line(
        &mut stdin,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "greet", "arguments": { "name": "pled" } }
        }),
    )
    .await;
    let call_resp = recv_line(&mut stdout_reader).await;
    assert_eq!(call_resp["id"], 3);
    assert_eq!(call_resp["result"]["isError"], false);
    assert_eq!(
        call_resp["result"]["content"],
        json!([{ "type": "text", "text": "hello, pled!" }])
    );

    drop(stdin);

    let output = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output())
        .await
        .expect("bridge exit timed out")
        .expect("wait_with_output");
    assert!(
        output.status.success(),
        "expected exit 0, got {:?}, stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr on clean exit, got: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    server_task.await.expect("server join").expect("server ok");
}

#[tokio::test]
async fn mcp_bridge_missing_socket_exits_nonzero_with_one_line_stderr() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("does-not-exist.sock");

    let output = Command::new(env!("CARGO_BIN_EXE_pled"))
        .args(["mcp-bridge", "--socket"])
        .arg(&missing)
        .stdin(Stdio::null())
        .output()
        .await
        .expect("run pled mcp-bridge");

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "expected 1 stderr line, got: {stderr:?}");
}

#[tokio::test]
async fn mcp_bridge_is_hidden_from_help() {
    let output = Command::new(env!("CARGO_BIN_EXE_pled"))
        .arg("--help")
        .output()
        .await
        .expect("run pled --help");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("mcp-bridge"),
        "mcp-bridge should be hidden from --help"
    );
}
