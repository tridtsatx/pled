use super::*;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn send_raw_request(port: u16, target: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("tcp connect");
    let req =
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.expect("tcp write");
    stream.flush().await.expect("tcp flush");

    let mut resp = Vec::new();
    stream.read_to_end(&mut resp).await.expect("tcp read");
    String::from_utf8_lossy(&resp).to_string()
}

#[tokio::test]
async fn test_callback_success_case() {
    let listener = bind_callback(None).expect("bind ephemeral callback");
    let port = listener.port();
    assert!(port > 0);
    assert_eq!(
        listener.redirect_uri("/oauth/callback"),
        format!("http://127.0.0.1:{port}/oauth/callback")
    );

    let client_handle = tokio::spawn(async move {
        send_raw_request(
            port,
            "/oauth/callback?code=auth_test_code_123&state=expected_state_abc",
        )
        .await
    });

    let params = listener
        .wait(Duration::from_secs(5), "expected_state_abc")
        .await
        .expect("wait for callback");

    assert_eq!(params.code.as_deref(), Some("auth_test_code_123"));
    assert_eq!(params.state.as_deref(), Some("expected_state_abc"));
    assert_eq!(params.error, None);
    assert!(params.is_success());

    let http_resp = client_handle.await.expect("client task");
    assert!(http_resp.starts_with("HTTP/1.1 200 OK"));
    assert!(http_resp.contains("Authorization Successful"));
}

#[tokio::test]
async fn test_callback_wrong_state_case() {
    let listener = bind_callback(None).expect("bind ephemeral callback");
    let port = listener.port();

    let client_handle = tokio::spawn(async move {
        send_raw_request(
            port,
            "/oauth/callback?code=some_code&state=attacker_manipulated_state",
        )
        .await
    });

    let result = listener
        .wait(Duration::from_secs(5), "legitimate_state")
        .await;
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(matches!(err, AuthError::Callback(_)));
    assert!(format!("{err}").contains("mismatch"));

    let http_resp = client_handle.await.expect("client task");
    assert!(http_resp.starts_with("HTTP/1.1 400 Bad Request"));
    assert!(http_resp.contains("Authorization Failed"));
}

#[tokio::test]
async fn test_callback_error_access_denied_case() {
    let listener = bind_callback(None).expect("bind ephemeral callback");
    let port = listener.port();

    let client_handle = tokio::spawn(async move {
        send_raw_request(
            port,
            "/oauth/callback?error=access_denied&state=my_csrf_state",
        )
        .await
    });

    let params = listener
        .wait(Duration::from_secs(5), "my_csrf_state")
        .await
        .expect("callback wait should succeed in parsing error param");

    assert_eq!(params.error.as_deref(), Some("access_denied"));
    assert_eq!(params.code, None);
    assert_eq!(params.state.as_deref(), Some("my_csrf_state"));
    assert!(!params.is_success());

    // into_result should return AuthError::Denied
    let into_res = params.into_result();
    assert!(matches!(into_res, Err(AuthError::Denied(ref s)) if s == "access_denied"));

    let http_resp = client_handle.await.expect("client task");
    assert!(http_resp.starts_with("HTTP/1.1 200 OK"));
    assert!(http_resp.contains("Authorization Failed"));
    assert!(http_resp.contains("access_denied"));
}

#[tokio::test(start_paused = true)]
async fn test_callback_timeout_case() {
    let listener = bind_callback(None).expect("bind ephemeral callback");

    let result = listener.wait(Duration::from_millis(60), "any_state").await;

    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(matches!(err, AuthError::Callback(_)));
    assert!(format!("{err}").contains("timed out"));
}

#[tokio::test]
async fn test_callback_exact_port_fails_when_busy_without_fallback() {
    let occupant = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind occupant");
    let busy_port = occupant.local_addr().expect("local addr").port();

    let err = match bind_callback_with(PortPolicy::Exact(busy_port)) {
        Ok(_) => panic!("exact port bind must fail when port is already occupied"),
        Err(err) => err,
    };
    let msg = format!("{err}");
    assert!(matches!(err, AuthError::Callback(_)));
    assert!(
        msg.contains(&format!("callback port {busy_port} is busy")),
        "expected clear busy-port message, got: {msg}"
    );
    assert!(
        msg.contains("another sign-in may still be waiting"),
        "expected sign-in hint in message, got: {msg}"
    );

    // PreferOrEphemeral explicitly falls back when the port is busy.
    let fallback =
        bind_callback_with(PortPolicy::PreferOrEphemeral(busy_port)).expect("fallback bind");
    assert_ne!(fallback.port(), busy_port);
    drop(fallback);

    // Releasing the occupant allows Exact binding to succeed.
    drop(occupant);
    // HACK: the port is free the moment `occupant` drops, but a parallel test that spawns a process
    // (browser_tests) forks this process, and on macOS the child keeps a copy of the listener's fd
    // until it execs. Retry for a bounded time instead of failing on that window. Remove when std
    // spawns without a fork window on macOS or the spawning tests no longer run in this binary.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let exact = loop {
        match bind_callback_with(PortPolicy::Exact(busy_port)) {
            Ok(listener) => break listener,
            Err(err) if std::time::Instant::now() >= deadline => {
                panic!("exact bind after release: {err}")
            }
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    assert_eq!(exact.port(), busy_port);
}

#[test]
fn callback_page_escapes_provider_text() {
    let html = render_callback_html(false, "Authorization Failed", "error: <script>x</script>");
    assert!(!html.contains("<script>x"));
    assert!(html.contains("&lt;script&gt;x&lt;/script&gt;"));
}

#[tokio::test]
async fn test_callback_skips_favicon_requests() {
    let listener = bind_callback(None).expect("bind ephemeral callback");
    let port = listener.port();

    let client_handle = tokio::spawn(async move {
        let fav1 = send_raw_request(port, "/favicon.ico").await;
        let fav2 = send_raw_request(port, "/favicon.ico?v=1").await;
        let callback =
            send_raw_request(port, "/oauth/callback?code=real_code&state=expected_state").await;
        (fav1, fav2, callback)
    });

    let params = listener
        .wait(Duration::from_secs(5), "expected_state")
        .await
        .expect("wait should skip favicon requests");
    assert_eq!(params.code.as_deref(), Some("real_code"));

    let (fav1, fav2, callback) = client_handle.await.expect("client task");
    assert!(fav1.starts_with("HTTP/1.1 204 No Content"));
    assert!(fav2.starts_with("HTTP/1.1 204 No Content"));
    assert!(callback.starts_with("HTTP/1.1 200 OK"));
}
