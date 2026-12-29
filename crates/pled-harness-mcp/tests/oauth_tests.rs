//! End-to-end MCP OAuth tests against local loopback TCP servers (no external network).

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pled_harness_auth::store::{AuthStore, mcp_provider_key};
use pled_harness_mcp::{McpError, McpPool, OAuthProgress, ServerStatus};
use pled_harness_types::{McpOAuthConfig, McpServerConfig};
use serde_json::{Value, json};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

struct HttpReq {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

async fn read_req(stream: &mut tokio::net::TcpStream) -> Result<HttpReq, std::io::Error> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "eof reading headers",
            ));
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end - 4]);
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while buf.len() - header_end < content_len {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body_end = header_end + (buf.len() - header_end).min(content_len);
    let body = String::from_utf8_lossy(&buf[header_end..body_end]).to_string();
    Ok(HttpReq {
        method,
        path,
        headers,
        body,
    })
}

async fn write_resp(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    reason: &str,
    extra_headers: &[(&str, &str)],
    body: &str,
) {
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    out.push_str(body);
    let _ = stream.write_all(out.as_bytes()).await;
    let _ = stream.flush().await;
}

fn form_param(body: &str, key: &str) -> Option<String> {
    body.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| url_decode(v))
    })
}

fn url_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn mcp_jsonrpc_reply(req_body: &str) -> String {
    let val: Value = serde_json::from_str(req_body).unwrap_or(Value::Null);
    let id = val.get("id").cloned().unwrap_or(json!(1));
    let method = val.get("method").and_then(|m| m.as_str()).unwrap_or("");
    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "serverInfo": { "name": "mock-oauth-mcp", "version": "1.0" }
            }
        })
        .to_string(),
        "notifications/initialized" => json!({ "jsonrpc": "2.0", "result": {} }).to_string(),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [{ "name": "ping", "description": "pong", "inputSchema": { "type": "object" } }]
            }
        })
        .to_string(),
        "tools/call" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "content": [{ "type": "text", "text": "pong" }],
                "isError": false
            }
        })
        .to_string(),
        _ => json!({ "jsonrpc": "2.0", "id": id, "result": {} }).to_string(),
    }
}

struct MockOAuthServer {
    origin: String,
    active_token: Arc<Mutex<String>>,
    refresh_calls: Arc<AtomicU32>,
    register_calls: Arc<AtomicU32>,
    mcp_calls: Arc<AtomicU32>,
    fail_refresh_invalid_grant: Arc<std::sync::atomic::AtomicBool>,
    always_401: Arc<std::sync::atomic::AtomicBool>,
    _shutdown: oneshot::Sender<()>,
}

async fn start_mock_server() -> MockOAuthServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let origin = format!("http://127.0.0.1:{port}");
    let active_token = Arc::new(Mutex::new("tok_initial".to_string()));
    let refresh_calls = Arc::new(AtomicU32::new(0));
    let register_calls = Arc::new(AtomicU32::new(0));
    let mcp_calls = Arc::new(AtomicU32::new(0));
    let fail_refresh_invalid_grant = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let always_401 = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

    let o = origin.clone();
    let tok = Arc::clone(&active_token);
    let rf = Arc::clone(&refresh_calls);
    let reg = Arc::clone(&register_calls);
    let mc = Arc::clone(&mcp_calls);
    let fail_rf = Arc::clone(&fail_refresh_invalid_grant);
    let a401 = Arc::clone(&always_401);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { break; };
                    let o = o.clone();
                    let tok = Arc::clone(&tok);
                    let rf = Arc::clone(&rf);
                    let reg = Arc::clone(&reg);
                    let mc = Arc::clone(&mc);
                    let fail_rf = Arc::clone(&fail_rf);
                    let a401 = Arc::clone(&a401);
                    tokio::spawn(async move {
                        let Ok(req) = read_req(&mut stream).await else { return; };
                        match (req.method.as_str(), req.path.as_str()) {
                            ("GET", "/.well-known/oauth-protected-resource/custom") => {
                                let body = json!({
                                    "resource": format!("{o}/mcp"),
                                    "authorization_servers": [o],
                                    "scopes_supported": ["mcp:use"]
                                }).to_string();
                                write_resp(&mut stream, 200, "OK", &[], &body).await;
                            }
                            ("GET", "/.well-known/oauth-protected-resource/mcp") => {
                                let body = json!({
                                    "resource": format!("{o}/mcp"),
                                    "authorization_servers": [o],
                                    "scopes_supported": ["mcp:use"]
                                }).to_string();
                                write_resp(&mut stream, 200, "OK", &[], &body).await;
                            }
                            ("GET", "/.well-known/oauth-authorization-server") => {
                                let body = json!({
                                    "issuer": o,
                                    "authorization_endpoint": format!("{o}/authorize"),
                                    "token_endpoint": format!("{o}/token"),
                                    "registration_endpoint": format!("{o}/register"),
                                    "code_challenge_methods_supported": ["S256"]
                                }).to_string();
                                write_resp(&mut stream, 200, "OK", &[], &body).await;
                            }
                            ("POST", "/register") => {
                                reg.fetch_add(1, Ordering::SeqCst);
                                let body = json!({
                                    "client_id": "registered-client",
                                    "token_endpoint_auth_method": "none"
                                }).to_string();
                                write_resp(&mut stream, 201, "Created", &[], &body).await;
                            }
                            ("POST", "/token") => {
                                let grant = form_param(&req.body, "grant_type").unwrap_or_default();
                                if grant == "authorization_code" {
                                    let verifier = form_param(&req.body, "code_verifier").unwrap_or_default();
                                    let code = form_param(&req.body, "code").unwrap_or_default();
                                    if code == "good_code" && verifier.len() >= 43 {
                                        let access = tok.lock().expect("tok").clone();
                                        let body = json!({
                                            "access_token": access,
                                            "refresh_token": "rf_1",
                                            "expires_in": 3600,
                                            "token_type": "Bearer"
                                        }).to_string();
                                        write_resp(&mut stream, 200, "OK", &[], &body).await;
                                    } else {
                                        write_resp(&mut stream, 400, "Bad Request", &[], r#"{"error":"invalid_grant"}"#).await;
                                    }
                                } else if grant == "refresh_token" {
                                    let count = rf.fetch_add(1, Ordering::SeqCst) + 1;
                                    // Brief delay so concurrent 401 callers overlap in SingleFlight.
                                    tokio::time::sleep(Duration::from_millis(60)).await;
                                    if fail_rf.load(Ordering::SeqCst) {
                                        write_resp(&mut stream, 400, "Bad Request", &[], r#"{"error":"invalid_grant"}"#).await;
                                    } else {
                                        let next = format!("tok_refreshed_{count}");
                                        *tok.lock().expect("tok") = next.clone();
                                        let body = json!({
                                            "access_token": next,
                                            "refresh_token": format!("rf_next_{count}"),
                                            "expires_in": 3600,
                                            "token_type": "Bearer"
                                        }).to_string();
                                        write_resp(&mut stream, 200, "OK", &[], &body).await;
                                    }
                                } else {
                                    write_resp(&mut stream, 400, "Bad Request", &[], r#"{"error":"unsupported_grant_type"}"#).await;
                                }
                            }
                            ("POST", "/mcp") => {
                                mc.fetch_add(1, Ordering::SeqCst);
                                let expected = format!("Bearer {}", tok.lock().expect("tok"));
                                let got = req.headers.get("authorization").map(String::as_str);
                                if a401.load(Ordering::SeqCst) || got != Some(expected.as_str()) {
                                    let www = format!(
                                        r#"Bearer resource_metadata="{o}/.well-known/oauth-protected-resource/custom", scope="mcp:use""#
                                    );
                                    write_resp(
                                        &mut stream,
                                        401,
                                        "Unauthorized",
                                        &[("WWW-Authenticate", &www)],
                                        r#"{"error":"unauthorized"}"#,
                                    ).await;
                                } else {
                                    let reply = mcp_jsonrpc_reply(&req.body);
                                    write_resp(&mut stream, 200, "OK", &[], &reply).await;
                                }
                            }
                            _ => {
                                write_resp(&mut stream, 404, "Not Found", &[], "{}").await;
                            }
                        }
                    });
                }
            }
        }
    });

    MockOAuthServer {
        origin,
        active_token,
        refresh_calls,
        register_calls,
        mcp_calls,
        fail_refresh_invalid_grant,
        always_401,
        _shutdown: shutdown_tx,
    }
}

fn http_server_cfg(
    url: String,
    oauth: Option<McpOAuthConfig>,
) -> BTreeMap<String, McpServerConfig> {
    let mut map = BTreeMap::new();
    map.insert(
        "remote".to_string(),
        McpServerConfig {
            url: Some(url),
            timeout_secs: 5,
            oauth,
            ..Default::default()
        },
    );
    map
}

fn send_browser_callback(auth_url: String) {
    tokio::spawn(async move {
        let query = auth_url.split_once('?').map(|(_, q)| q).unwrap_or("");
        let redirect_uri = form_param(query, "redirect_uri").expect("redirect_uri");
        let state = form_param(query, "state").expect("state");
        assert!(auth_url.contains("code_challenge_method=S256"));
        let addr = redirect_uri
            .strip_prefix("http://")
            .and_then(|s| s.split('/').next())
            .expect("host:port")
            .to_string();

        // First send /favicon.ico to verify the listener ignores it and keeps waiting.
        if let Ok(mut fav) = tokio::net::TcpStream::connect(&addr).await {
            let _ = fav
                .write_all(
                    format!(
                        "GET /favicon.ico HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await;
            let mut sink = Vec::new();
            let _ = fav.read_to_end(&mut sink).await;
            assert!(String::from_utf8_lossy(&sink).starts_with("HTTP/1.1 204"));
        }

        let mut cb = tokio::net::TcpStream::connect(&addr)
            .await
            .expect("callback connect");
        let req = format!(
            "GET /oauth/callback?code=good_code&state={state} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
        );
        cb.write_all(req.as_bytes()).await.expect("write cb");
        let mut resp = Vec::new();
        cb.read_to_end(&mut resp).await.expect("read cb");
        assert!(String::from_utf8_lossy(&resp).starts_with("HTTP/1.1 200 OK"));
    });
}

#[tokio::test]
async fn full_oauth_flow_refresh_failure_and_logout() {
    let srv = start_mock_server().await;
    let tmp = tempdir().expect("tempdir");
    let auth_path = tmp.path().join("auth.json");

    let pool = McpPool::new(
        http_server_cfg(format!("{}/mcp", srv.origin), None),
        None,
        None,
    );
    pool.set_auth_store_path(Some(auth_path.clone()));
    pool.oauth().set_login_timeout(Duration::from_secs(5));
    pool.oauth().set_browser_opener(Arc::new(|url| {
        send_browser_callback(url.to_string());
        Ok(())
    }));

    // 1. Before login, hitting MCP yields AuthRequired (not flattened into Spawn) and sets status.
    let err = pool
        .list_tools("remote")
        .await
        .expect_err("must require auth");
    match err {
        McpError::AuthRequired {
            server,
            resource_metadata,
            ..
        } => {
            assert_eq!(server, "remote");
            assert_eq!(
                resource_metadata.as_deref(),
                Some(
                    format!("{}/.well-known/oauth-protected-resource/custom", srv.origin).as_str()
                )
            );
        }
        other => panic!("expected AuthRequired, got: {other:?}"),
    }
    assert!(pool.is_auth_required("remote"));
    assert!(!pool.is_oauth_signed_in("remote"));
    assert!(matches!(
        pool.statuses()[0].1,
        ServerStatus::AuthRequired { .. }
    ));

    // 2. Interactive login discovers 9728 -> 8414 -> 7591, ignores /favicon.ico, stores mcp:remote.
    let stages = Arc::new(Mutex::new(Vec::<OAuthProgress>::new()));
    let stages_cb = Arc::clone(&stages);
    pool.start_oauth(
        "remote",
        Arc::new(move |p| {
            stages_cb.lock().expect("stages").push(p);
        }),
    )
    .await
    .expect("start_oauth");

    assert_eq!(srv.register_calls.load(Ordering::SeqCst), 1);
    assert!(pool.is_oauth_signed_in("remote"));
    assert!(!pool.is_auth_required("remote"));
    let store = AuthStore::load_from(&auth_path).expect("load auth store");
    assert_eq!(
        store
            .get(&mcp_provider_key("remote"))
            .map(|a| a.access.as_str()),
        Some("tok_initial")
    );
    assert!(stages.lock().expect("stages").len() >= 3);

    // 3. Authenticated MCP call succeeds.
    let tools = pool.list_tools("remote").await.expect("list tools");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "ping");

    // 4. Server rotates token -> concurrent 401 calls share ONE SingleFlight refresh and retry once.
    *srv.active_token.lock().expect("tok") = "tok_server_rotated".to_string();
    let (r1, r2) = tokio::join!(
        pool.call("remote", "ping", json!({})),
        pool.call("remote", "ping", json!({}))
    );
    assert_eq!(r1.expect("call 1").content, "pong");
    assert_eq!(r2.expect("call 2").content, "pong");
    assert_eq!(srv.refresh_calls.load(Ordering::SeqCst), 1);

    let refreshed_store = AuthStore::load_from(&auth_path).expect("reload store");
    let stored_after_refresh = refreshed_store
        .get(&mcp_provider_key("remote"))
        .expect("stored")
        .access
        .clone();
    assert!(stored_after_refresh.starts_with("tok_refreshed_"));

    // 5. Server rejects token and returns invalid_grant on refresh -> AuthRequired, not retried.
    *srv.active_token.lock().expect("tok") = "tok_force_401".to_string();
    srv.fail_refresh_invalid_grant.store(true, Ordering::SeqCst);
    let mcp_before = srv.mcp_calls.load(Ordering::SeqCst);
    let err = pool
        .call("remote", "ping", json!({}))
        .await
        .expect_err("invalid_grant must yield AuthRequired");
    assert!(matches!(err, McpError::AuthRequired { .. }), "got: {err:?}");
    assert!(pool.is_auth_required("remote"));
    assert_eq!(srv.mcp_calls.load(Ordering::SeqCst), mcp_before + 1);
    let refreshes_after_terminal = srv.refresh_calls.load(Ordering::SeqCst);

    // Subsequent call sees terminal RefreshState and avoids another doomed refresh request.
    let err2 = pool
        .call("remote", "ping", json!({}))
        .await
        .expect_err("still auth required");
    assert!(matches!(err2, McpError::AuthRequired { .. }));
    assert_eq!(
        srv.refresh_calls.load(Ordering::SeqCst),
        refreshes_after_terminal
    );

    // 6. Logout clears AuthStore and resets status to Stopped.
    pool.logout_oauth("remote").await.expect("logout");
    assert!(!pool.is_oauth_signed_in("remote"));
    assert_eq!(pool.statuses()[0].1, ServerStatus::Stopped);
    let after_logout = AuthStore::load_from(&auth_path).expect("reload after logout");
    assert!(after_logout.get(&mcp_provider_key("remote")).is_none());
}

#[tokio::test]
async fn forty_one_after_successful_refresh_stops_after_one_retry() {
    let srv = start_mock_server().await;
    srv.always_401.store(true, Ordering::SeqCst);
    let tmp = tempdir().expect("tempdir");
    let auth_path = tmp.path().join("auth.json");

    let oauth_cfg = McpOAuthConfig {
        client_id: Some("explicit-client".to_string()),
        authorization_url: Some(format!("{}/authorize", srv.origin)),
        token_url: Some(format!("{}/token", srv.origin)),
        ..Default::default()
    };
    let pool = McpPool::new(
        http_server_cfg(format!("{}/mcp", srv.origin), Some(oauth_cfg)),
        None,
        None,
    );
    pool.set_auth_store_path(Some(auth_path));
    pool.oauth().set_browser_opener(Arc::new(|url| {
        send_browser_callback(url.to_string());
        Ok(())
    }));

    pool.start_oauth("remote", Arc::new(|_| {}))
        .await
        .expect("explicit login");
    assert_eq!(srv.register_calls.load(Ordering::SeqCst), 0);

    let err = pool
        .list_tools("remote")
        .await
        .expect_err("persistent 401 must fail with AuthRequired");
    assert!(matches!(err, McpError::AuthRequired { .. }), "got: {err:?}");
    assert_eq!(srv.refresh_calls.load(Ordering::SeqCst), 1);
    assert_eq!(srv.mcp_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn cancel_oauth_aborts_pending_callback() {
    let srv = start_mock_server().await;
    let tmp = tempdir().expect("tempdir");
    let pool = McpPool::new(
        http_server_cfg(format!("{}/mcp", srv.origin), None),
        None,
        None,
    );
    pool.set_auth_store_path(Some(tmp.path().join("auth.json")));
    pool.oauth().set_login_timeout(Duration::from_secs(30));

    let (opened_tx, opened_rx) = oneshot::channel::<()>();
    let opened_tx = Arc::new(Mutex::new(Some(opened_tx)));
    pool.oauth().set_browser_opener(Arc::new(move |_| {
        if let Some(tx) = opened_tx.lock().expect("tx").take() {
            let _ = tx.send(());
        }
        Ok(())
    }));

    let pool_task = Arc::clone(&pool);
    let handle =
        tokio::spawn(async move { pool_task.start_oauth("remote", Arc::new(|_| {})).await });
    opened_rx.await.expect("browser opened");
    assert!(pool.cancel_oauth("remote"));
    let res = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("login finished promptly")
        .expect("task joined");
    assert!(res.is_err());
    assert!(!pool.cancel_oauth("remote"));
}

#[tokio::test]
async fn forty_one_without_refresh_token_returns_auth_required() {
    let srv = start_mock_server().await;
    let tmp = tempdir().expect("tempdir");
    let auth_path = tmp.path().join("auth.json");

    let mut store = AuthStore::new_empty(&auth_path);
    store.upsert(
        &mcp_provider_key("remote"),
        pled_harness_auth::store::Account {
            label: "default".to_string(),
            kind: "oauth".to_string(),
            access: "expired_no_refresh".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: {
                let mut m = serde_json::Map::new();
                m.insert(
                    "mcp_oauth".to_string(),
                    json!({
                        "token_url": format!("{}/token", srv.origin),
                        "client_id": "cid"
                    }),
                );
                m
            },
        },
    );
    store.save().expect("save store");

    let pool = McpPool::new(
        http_server_cfg(format!("{}/mcp", srv.origin), None),
        None,
        None,
    );
    pool.set_auth_store_path(Some(auth_path));

    let err = pool
        .list_tools("remote")
        .await
        .expect_err("must require auth when no refresh token exists");
    assert!(matches!(err, McpError::AuthRequired { .. }), "got: {err:?}");
    assert!(pool.is_auth_required("remote"));
    assert_eq!(srv.refresh_calls.load(Ordering::SeqCst), 0);
    assert_eq!(srv.mcp_calls.load(Ordering::SeqCst), 1);
}
