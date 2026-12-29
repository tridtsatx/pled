use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::McpServerConfig;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Notify;

use crate::transport::http::HttpTransport;

use super::http::{HttpMcpHub, MAX_ROUTES};
use super::http_wire::{MAX_HTTP_BODY_BYTES, ct_eq, is_allowed_loopback_host, is_allowed_origin};
use super::types::{
    CancelSignal, McpServerError, ServedTool, ServerInfo, ToolCallOutcome, ToolServer,
};

struct TestToolServer {
    slow_started: Arc<Notify>,
    slow_cancelled: Arc<Notify>,
    was_cancelled: Arc<AtomicBool>,
}

impl TestToolServer {
    fn new() -> Self {
        Self {
            slow_started: Arc::new(Notify::new()),
            slow_cancelled: Arc::new(Notify::new()),
            was_cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[async_trait]
impl ToolServer for TestToolServer {
    fn tools(&self) -> Vec<ServedTool> {
        vec![ServedTool {
            name: "echo".to_string(),
            description: "Echo input".to_string(),
            input_schema: json!({ "type": "object" }),
            meta: None,
        }]
    }

    async fn call(&self, name: &str, arguments: Value, cancel: CancelSignal) -> ToolCallOutcome {
        match name {
            "echo" => {
                let msg = arguments.get("msg").and_then(Value::as_str).unwrap_or("");
                ToolCallOutcome::text(format!("http-echo:{msg}"))
            }
            "slow" => {
                self.slow_started.notify_one();
                tokio::select! {
                    _ = cancel.cancelled() => {
                        self.was_cancelled.store(true, Ordering::SeqCst);
                        self.slow_cancelled.notify_one();
                        ToolCallOutcome::error("cancelled")
                    }
                    _ = tokio::time::sleep(Duration::from_millis(350)) => {
                        ToolCallOutcome::text("slow-done")
                    }
                }
            }
            "hang" => {
                self.slow_started.notify_one();
                cancel.cancelled().await;
                self.was_cancelled.store(true, Ordering::SeqCst);
                self.slow_cancelled.notify_one();
                ToolCallOutcome::error("cancelled")
            }
            other => ToolCallOutcome::error(format!("unknown:{other}")),
        }
    }
}

async fn raw_http(port: u16, req: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    stream.write_all(req.as_bytes()).await.expect("write");
    stream.flush().await.expect("flush");
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut buf))
        .await
        .expect("read timeout");
    String::from_utf8_lossy(&buf).into_owned()
}

fn post_req(
    port: u16,
    path: &str,
    auth: Option<&str>,
    session_id: Option<&str>,
    accept: &str,
    body: &str,
) -> String {
    let mut out = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: {accept}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(a) = auth {
        out.push_str(&format!("Authorization: {a}\r\n"));
    }
    if let Some(sid) = session_id {
        out.push_str(&format!("Mcp-Session-Id: {sid}\r\n"));
    }
    out.push_str("\r\n");
    out.push_str(body);
    out
}

fn extract_header(resp: &str, name: &str) -> Option<String> {
    let head = resp.split("\r\n\r\n").next()?;
    let target = name.to_ascii_lowercase();
    head.lines().skip(1).find_map(|line| {
        let (k, v) = line.split_once(':')?;
        (k.trim().eq_ignore_ascii_case(&target)).then(|| v.trim().to_string())
    })
}

fn response_body(resp: &str) -> &str {
    resp.split_once("\r\n\r\n").map_or("", |(_, b)| b)
}

#[test]
fn host_origin_and_ct_eq_validators() {
    assert!(is_allowed_loopback_host("127.0.0.1:4321", 4321));
    assert!(is_allowed_loopback_host("localhost:4321", 4321));
    assert!(is_allowed_loopback_host("[::1]:4321", 4321));
    assert!(!is_allowed_loopback_host("127.0.0.1:9999", 4321));
    assert!(!is_allowed_loopback_host("evil.example:4321", 4321));

    assert!(is_allowed_origin(None));
    assert!(is_allowed_origin(Some("http://127.0.0.1:1234")));
    assert!(is_allowed_origin(Some("https://localhost:8443/app")));
    assert!(is_allowed_origin(Some("http://[::1]")));
    assert!(!is_allowed_origin(Some("https://evil.example")));

    assert!(ct_eq(b"secret-token", b"secret-token"));
    assert!(!ct_eq(b"secret-token", b"secret-tokeN"));
    assert!(!ct_eq(b"short", b"longer"));
}

#[tokio::test]
async fn full_lifecycle_json_sse_keepalive_progress_and_delete() {
    let hub = HttpMcpHub::bind_with_keepalive(Duration::from_millis(80))
        .await
        .expect("bind");
    let srv = Arc::new(TestToolServer::new());
    let guard = hub
        .register_route(srv, ServerInfo::new("pled-http-test", "0.1.0"))
        .expect("register");
    let port = hub.port();
    let path = format!("/mcp/{}", guard.route_id());
    let auth = format!("Bearer {}", guard.bearer_token());

    // 1. initialize
    let init_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "capabilities": {} }
    })
    .to_string();
    let init_resp = raw_http(
        port,
        &post_req(
            port,
            &path,
            Some(&auth),
            None,
            "application/json, text/event-stream",
            &init_body,
        ),
    )
    .await;
    assert!(init_resp.starts_with("HTTP/1.1 200 OK"), "{init_resp}");
    let sid = extract_header(&init_resp, "Mcp-Session-Id").expect("session id header");
    let init_json: Value = serde_json::from_str(response_body(&init_resp)).expect("init json");
    assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");

    // 2. notifications/initialized -> 202
    let notif_resp = raw_http(
        port,
        &post_req(
            port,
            &path,
            Some(&auth),
            Some(&sid),
            "application/json",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        ),
    )
    .await;
    assert!(
        notif_resp.starts_with("HTTP/1.1 202 Accepted"),
        "{notif_resp}"
    );

    // 3. tools/list
    let list_resp = raw_http(
        port,
        &post_req(
            port,
            &path,
            Some(&auth),
            Some(&sid),
            "application/json",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        ),
    )
    .await;
    assert!(list_resp.starts_with("HTTP/1.1 200 OK"), "{list_resp}");
    let list_json: Value = serde_json::from_str(response_body(&list_resp)).expect("list json");
    assert_eq!(list_json["result"]["tools"][0]["name"], "echo");

    // 4. tools/call (JSON)
    let call_resp = raw_http(
        port,
        &post_req(
            port,
            &path,
            Some(&auth),
            Some(&sid),
            "application/json",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo","arguments":{"msg":"ok"}}}"#,
        ),
    )
    .await;
    assert!(call_resp.starts_with("HTTP/1.1 200 OK"), "{call_resp}");
    let call_json: Value = serde_json::from_str(response_body(&call_resp)).expect("call json");
    assert_eq!(call_json["result"]["content"][0]["text"], "http-echo:ok");

    // 5. tools/call (SSE with keepalive + progressToken)
    let sse_resp = raw_http(
        port,
        &post_req(
            port,
            &path,
            Some(&auth),
            Some(&sid),
            "application/json, text/event-stream",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"slow","_meta":{"progressToken":"tok-1"}}}"#,
        ),
    )
    .await;
    assert!(sse_resp.starts_with("HTTP/1.1 200 OK"), "{sse_resp}");
    assert_eq!(
        extract_header(&sse_resp, "Content-Type").as_deref(),
        Some("text/event-stream")
    );
    assert!(sse_resp.contains(": keepalive"), "{sse_resp}");
    assert!(sse_resp.contains("notifications/progress"), "{sse_resp}");
    assert!(sse_resp.contains("tok-1"), "{sse_resp}");
    assert!(sse_resp.contains("slow-done"), "{sse_resp}");

    // 6. GET -> 405 with Allow: POST, DELETE
    let get_resp = raw_http(
        port,
        &format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: {auth}\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(
        get_resp.starts_with("HTTP/1.1 405 Method Not Allowed"),
        "{get_resp}"
    );
    assert_eq!(
        extract_header(&get_resp, "Allow").as_deref(),
        Some("POST, DELETE")
    );

    // 7. DELETE -> 204, subsequent POST with deleted sid -> 404
    let del_resp = raw_http(
        port,
        &format!(
            "DELETE {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: {auth}\r\nMcp-Session-Id: {sid}\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(
        del_resp.starts_with("HTTP/1.1 204 No Content"),
        "{del_resp}"
    );

    let stale_resp = raw_http(
        port,
        &post_req(
            port,
            &path,
            Some(&auth),
            Some(&sid),
            "application/json",
            r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#,
        ),
    )
    .await;
    assert!(
        stale_resp.starts_with("HTTP/1.1 404 Not Found"),
        "{stale_resp}"
    );

    guard.unregister();
    let gone_resp = raw_http(
        port,
        &post_req(
            port,
            &path,
            Some(&auth),
            None,
            "application/json",
            r#"{"jsonrpc":"2.0","id":6,"method":"ping"}"#,
        ),
    )
    .await;
    assert!(
        gone_resp.starts_with("HTTP/1.1 404 Not Found"),
        "{gone_resp}"
    );
    hub.shutdown();
}

#[tokio::test]
async fn security_rejects_bad_auth_without_www_authenticate_host_origin_and_oversized() {
    let hub = HttpMcpHub::bind().await.expect("bind");
    let srv = Arc::new(TestToolServer::new());
    let guard = hub
        .register_route(srv, ServerInfo::new("pled-sec", "0.1.0"))
        .expect("register");
    let port = hub.port();
    let path = format!("/mcp/{}", guard.route_id());
    let auth = format!("Bearer {}", guard.bearer_token());

    // Wrong bearer -> 401 WITHOUT WWW-Authenticate.
    let bad_auth = raw_http(
        port,
        &post_req(
            port,
            &path,
            Some("Bearer wrong"),
            None,
            "application/json",
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        ),
    )
    .await;
    assert!(
        bad_auth.starts_with("HTTP/1.1 401 Unauthorized"),
        "{bad_auth}"
    );
    assert!(
        extract_header(&bad_auth, "WWW-Authenticate").is_none(),
        "401 must omit WWW-Authenticate: {bad_auth}"
    );

    // Missing bearer -> 401 WITHOUT WWW-Authenticate.
    let no_auth = raw_http(
        port,
        &post_req(
            port,
            &path,
            None,
            None,
            "application/json",
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        ),
    )
    .await;
    assert!(
        no_auth.starts_with("HTTP/1.1 401 Unauthorized"),
        "{no_auth}"
    );
    assert!(extract_header(&no_auth, "WWW-Authenticate").is_none());

    // Bad Host -> 403.
    let bad_host = raw_http(
        port,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: evil.example:{port}\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        ),
    )
    .await;
    assert!(bad_host.starts_with("HTTP/1.1 403 Forbidden"), "{bad_host}");

    // Bad Origin -> 403.
    let bad_origin = raw_http(
        port,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        ),
    )
    .await;
    assert!(
        bad_origin.starts_with("HTTP/1.1 403 Forbidden"),
        "{bad_origin}"
    );

    // Unknown route -> 404.
    let unknown = raw_http(
        port,
        &post_req(
            port,
            "/mcp/does-not-exist",
            Some(&auth),
            None,
            "application/json",
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        ),
    )
    .await;
    assert!(unknown.starts_with("HTTP/1.1 404 Not Found"), "{unknown}");

    // Oversized body -> 413.
    let too_big_len = MAX_HTTP_BODY_BYTES + 1;
    let oversized = raw_http(
        port,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: {too_big_len}\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(
        oversized.starts_with("HTTP/1.1 413 Payload Too Large"),
        "{oversized}"
    );

    // Wrong Content-Type -> 415.
    let wrong_ct = raw_http(
        port,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: {auth}\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        ),
    )
    .await;
    assert!(
        wrong_ct.starts_with("HTTP/1.1 415 Unsupported Media Type"),
        "{wrong_ct}"
    );

    // Chunked body works cleanly.
    let ping = r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#;
    let chunked_req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{ping}\r\n0\r\n\r\n",
        ping.len()
    );
    let chunked_resp = raw_http(port, &chunked_req).await;
    assert!(
        chunked_resp.starts_with("HTTP/1.1 200 OK"),
        "{chunked_resp}"
    );
    assert!(chunked_resp.contains(r#""id":9"#), "{chunked_resp}");

    hub.shutdown();
}

#[tokio::test]
async fn tcp_disconnect_cancels_inflight_sse_call_and_route_cap_enforced() {
    let hub = HttpMcpHub::bind_with_keepalive(Duration::from_secs(10))
        .await
        .expect("bind");
    let srv = Arc::new(TestToolServer::new());
    let started = Arc::clone(&srv.slow_started);
    let cancelled = Arc::clone(&srv.slow_cancelled);
    let was_cancelled = Arc::clone(&srv.was_cancelled);
    let guard = hub
        .register_route(srv, ServerInfo::new("pled-cancel", "0.1.0"))
        .expect("register");
    let port = hub.port();
    let path = format!("/mcp/{}", guard.route_id());
    let auth = format!("Bearer {}", guard.bearer_token());

    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    let req = post_req(
        port,
        &path,
        Some(&auth),
        None,
        "application/json, text/event-stream",
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"hang"}}"#,
    );
    stream.write_all(req.as_bytes()).await.expect("write");
    stream.flush().await.expect("flush");
    started.notified().await;
    drop(stream);

    tokio::time::timeout(Duration::from_secs(5), cancelled.notified())
        .await
        .expect("tool call should be cancelled on TCP disconnect");
    assert!(was_cancelled.load(Ordering::SeqCst));

    // Fill route table up to MAX_ROUTES (1 already registered).
    let mut guards = Vec::new();
    for _ in 1..MAX_ROUTES {
        guards.push(
            hub.register_route(Arc::new(TestToolServer::new()), ServerInfo::default())
                .expect("within cap"),
        );
    }
    let err = hub
        .register_route(Arc::new(TestToolServer::new()), ServerInfo::default())
        .expect_err("over cap");
    assert!(matches!(
        err,
        McpServerError::TooManyRoutes {
            max_routes: MAX_ROUTES
        }
    ));

    drop(guards);
    drop(guard);
    hub.shutdown();
}

#[tokio::test]
async fn cross_checks_with_pled_http_transport_client() {
    let hub = HttpMcpHub::bind().await.expect("bind");
    let srv = Arc::new(TestToolServer::new());
    let guard = hub
        .register_route(srv, ServerInfo::new("pled-interop", "0.1.0"))
        .expect("register");

    let mut headers = BTreeMap::new();
    headers.insert(
        "Authorization".to_string(),
        format!("Bearer {}", guard.bearer_token()),
    );
    let cfg = McpServerConfig {
        url: Some(guard.url().to_string()),
        headers,
        ..McpServerConfig::default()
    };

    let client = HttpTransport::start("p", &cfg, None, false, 0)
        .await
        .expect("client start");
    let init = client
        .request(
            "initialize",
            Some(json!({ "protocolVersion": "2025-06-18", "capabilities": {} })),
            Duration::from_secs(5),
        )
        .await
        .expect("initialize");
    assert_eq!(init.result.unwrap()["protocolVersion"], "2025-06-18");

    let call = client
        .request(
            "tools/call",
            Some(json!({ "name": "echo", "arguments": { "msg": "interop" } })),
            Duration::from_secs(5),
        )
        .await
        .expect("tools/call");
    assert_eq!(
        call.result.unwrap()["content"][0]["text"],
        "http-echo:interop"
    );

    hub.shutdown();
}
