use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_one_shot_server(
    handler: impl Fn(String, String) -> (u16, String) + Send + Sync + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handler = std::sync::Arc::new(handler);
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let handler = std::sync::Arc::clone(&handler);
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 1024];
                let header_end = loop {
                    let Ok(n) = stream.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end - 4]);
                let first = head.lines().next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let (status, body) = handler(method, path);
                let resp = format!(
                    "HTTP/1.1 {status} Status\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[tokio::test]
async fn discovers_rfc9728_then_rfc8414_and_registers_client() {
    let base = std::sync::Arc::new(std::sync::OnceLock::<String>::new());
    let base_cb = std::sync::Arc::clone(&base);
    let url = spawn_one_shot_server(move |method, path| {
        let origin = base_cb.get().map(String::as_str).unwrap_or("");
        match (method.as_str(), path.as_str()) {
            ("GET", "/.well-known/oauth-protected-resource/mcp") => (
                200,
                serde_json::json!({
                    "resource": format!("{origin}/mcp"),
                    "authorization_servers": [origin],
                    "scopes_supported": ["tools:read"]
                })
                .to_string(),
            ),
            ("GET", "/.well-known/oauth-authorization-server") => (
                200,
                serde_json::json!({
                    "issuer": origin,
                    "authorization_endpoint": format!("{origin}/authorize"),
                    "token_endpoint": format!("{origin}/token"),
                    "registration_endpoint": format!("{origin}/register"),
                    "code_challenge_methods_supported": ["S256"]
                })
                .to_string(),
            ),
            ("POST", "/register") => (
                201,
                serde_json::json!({
                    "client_id": "dyn-client-1",
                    "token_endpoint_auth_method": "none"
                })
                .to_string(),
            ),
            _ => (404, "{}".to_string()),
        }
    })
    .await;
    let _ = base.set(url.clone());

    let client = Client::new();
    let server_url = Url::parse(&format!("{url}/mcp")).expect("server url");
    let resolved = resolve_oauth_config(
        &client,
        &server_url,
        None,
        None,
        None,
        Duration::from_secs(5),
    )
    .await
    .expect("resolve oauth config");

    assert_eq!(resolved.authorization_url, format!("{url}/authorize"));
    assert_eq!(resolved.token_url, format!("{url}/token"));
    assert_eq!(
        resolved.registration_url.as_deref(),
        Some(format!("{url}/register").as_str())
    );
    assert_eq!(resolved.scopes, vec!["tools:read"]);

    let reg = register_dynamic_client(
        &client,
        resolved.registration_url.as_deref().expect("reg url"),
        "http://127.0.0.1:12345/oauth/callback",
        &resolved.scopes,
        Duration::from_secs(5),
    )
    .await
    .expect("register client");
    assert_eq!(reg.client_id, "dyn-client-1");
}

#[tokio::test]
async fn falls_back_to_oidc_discovery_and_rejects_missing_s256() {
    let base = std::sync::Arc::new(std::sync::OnceLock::<String>::new());
    let base_cb = std::sync::Arc::clone(&base);
    let url = spawn_one_shot_server(move |_, path| {
        let origin = base_cb.get().map(String::as_str).unwrap_or("");
        match path.as_str() {
            "/.well-known/openid-configuration" => (
                200,
                serde_json::json!({
                    "issuer": origin,
                    "authorization_endpoint": format!("{origin}/auth"),
                    "token_endpoint": format!("{origin}/tok"),
                    "code_challenge_methods_supported": ["plain"]
                })
                .to_string(),
            ),
            _ => (404, "{}".to_string()),
        }
    })
    .await;
    let _ = base.set(url.clone());

    let client = Client::new();
    let err = discover_authorization_server(&client, &url, Duration::from_secs(5))
        .await
        .expect_err("must reject missing S256");
    assert!(err.contains("S256"), "unexpected error: {err}");
}

#[tokio::test]
async fn rejects_oversized_metadata_response() {
    let url = spawn_one_shot_server(|_, _| {
        let oversized = "x".repeat(MAX_JSON_BODY_BYTES + 1024);
        (200, format!(r#"{{"pad":"{oversized}"}}"#))
    })
    .await;

    let client = Client::new();
    let err = discover_authorization_server(&client, &url, Duration::from_secs(5))
        .await
        .expect_err("oversized body must fail");
    assert!(err.contains("limit"), "unexpected error: {err}");
}
