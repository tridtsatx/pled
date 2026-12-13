use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::StreamExt;
use pled_harness_types::{Message, ProviderConfig, ProviderDefaults};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{
    CONNECT_FLAG_END_STREAM, ConnectClient, ConnectFrameDecoder, encode_connect_frame,
    map_connect_error_code, parse_connect_error,
};
use crate::devin::Devin;
use crate::{CompletionRequest, Provider, ProviderError, ResponseStage, shared};

fn make_devin(base_url: &str, catalog: bool, max_retries: u32, stream_idle_secs: u64) -> Devin {
    let cfg = ProviderConfig {
        base_url: base_url.to_string(),
        catalog,
        ..Default::default()
    };
    let defaults = ProviderDefaults {
        max_retries,
        stream_idle_secs,
        ..ProviderDefaults::default()
    };
    Devin::new(
        "devin",
        cfg,
        defaults,
        "key",
        "token",
        base_url,
        BTreeMap::new(),
    )
    .expect("valid devin provider")
    .with_backoff_base(Duration::from_millis(5))
}

fn chat_request() -> CompletionRequest {
    CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "swe-1-6-fast".to_string(),
        system_static: String::new(),
        system_dynamic: String::new(),
        messages: shared(vec![Message::user("hi")]),
        tools: Vec::new(),
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    }
}

#[test]
fn connect_error_classifies_region_blocks_separately_from_auth() {
    let body = r#"{"code":"permission_denied","message":"Devin is not available in your region."}"#;
    let err = parse_connect_error(body, 403);
    assert!(
        matches!(err, ProviderError::RegionBlocked { .. }),
        "{err:?}"
    );
    assert!(!err.is_retryable());

    let http_451 = parse_connect_error(r#"{"code":"unknown","message":"blocked"}"#, 451);
    assert!(
        matches!(http_451, ProviderError::RegionBlocked { .. }),
        "{http_451:?}"
    );

    let plain_451 = parse_connect_error("Unavailable For Legal Reasons", 451);
    assert!(
        matches!(plain_451, ProviderError::RegionBlocked { .. }),
        "{plain_451:?}"
    );

    // Connect streaming trailer arrives over HTTP 200 with code=permission_denied.
    let trailer = map_connect_error_code(
        "permission_denied",
        "Devin is not available in your region.".to_string(),
        200,
    );
    assert!(
        matches!(trailer, ProviderError::RegionBlocked { .. }),
        "{trailer:?}"
    );

    // Non-region 403 stays Auth.
    let auth = parse_connect_error(
        r#"{"code":"permission_denied","message":"Invalid session token"}"#,
        403,
    );
    assert!(matches!(auth, ProviderError::Auth(_)), "{auth:?}");
}

#[test]
fn context_overflow_in_connect_status_and_trailer() {
    let body = r#"{"code":"invalid_argument","message":"Input exceeds the context window of this model."}"#;
    assert!(matches!(
        parse_connect_error(body, 400),
        ProviderError::ContextLength(_)
    ));
    let body = r#"{"code":"resource_exhausted","message":"context length exceeded"}"#;
    assert!(matches!(
        parse_connect_error(body, 413),
        ProviderError::ContextLength(_)
    ));
    assert!(matches!(
        parse_connect_error(body, 429),
        ProviderError::RateLimited(_)
    ));
    let payload = br#"{"error":{"code":"invalid_argument","message":"prompt is too long: 32769 tokens > 32768 maximum"}}"#;
    let frames = ConnectFrameDecoder::new()
        .feed(&encode_connect_frame(CONNECT_FLAG_END_STREAM, payload))
        .unwrap();
    assert!(matches!(
        frames[0].end_error(),
        Some(ProviderError::ContextLength(_))
    ));
}

#[test]
fn streaming_trailer_recognizes_upstream_errors_inside_http_success() {
    for payload in [
        r#"{"error":{"code":"server_is_overloaded","message":"busy"}}"#,
        r#"{"error":{"type":"server_error","message":"busy"}}"#,
        r#"{"error":{"code":"unknown","type":"server_error","message":"busy"}}"#,
    ] {
        let frame = encode_connect_frame(CONNECT_FLAG_END_STREAM, payload.as_bytes());
        let frames = ConnectFrameDecoder::new().feed(&frame).unwrap();
        assert!(frames[0].end_error().unwrap().is_retryable());
    }
}

#[test]
fn streaming_trailer_region_block_decodes_as_region_blocked() {
    let payload = br#"{"error":{"code":"permission_denied","message":"Devin is not available in your region."}}"#;
    let frame = encode_connect_frame(CONNECT_FLAG_END_STREAM, payload);
    let mut decoder = ConnectFrameDecoder::new();
    let frames = decoder.feed(&frame).expect("decode");
    assert_eq!(frames.len(), 1);
    assert!(matches!(
        frames[0].end_error(),
        Some(ProviderError::RegionBlocked { .. })
    ));
}

#[tokio::test]
async fn devin_403_region_block_is_actionable_and_not_retried() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf).await;
            let body = r#"{"code":"permission_denied","message":"Devin is not available in your region."}"#;
            let resp = format!(
                "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.flush().await;
        }
    });

    let provider = make_devin(&format!("http://127.0.0.1:{port}"), false, 3, 5);
    let err = match provider.complete(chat_request()).await {
        Err(err) => err,
        Ok(_) => panic!("403 region block must fail"),
    };
    assert!(
        matches!(err, ProviderError::RegionBlocked { ref provider } if provider == "Devin"),
        "{err:?}"
    );
    let msg = err.to_string();
    assert!(
        msg.contains(
            "Devin is not available from your network region — set a proxy for this provider in Settings → Providers → Devin → Proxy"
        ),
        "{msg}"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "region block must not retry"
    );
    server.abort();
}

#[tokio::test]
async fn devin_451_and_catalog_region_block_surface_immediately() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf).await;
            let body = "Unavailable For Legal Reasons";
            let resp = format!(
                "HTTP/1.1 451 Unavailable For Legal Reasons\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.flush().await;
        }
    });

    // With catalog=true, GetCliModelConfigs hits 451 and complete() fails right away.
    let provider = make_devin(&format!("http://127.0.0.1:{port}"), true, 2, 5);
    let err = match provider.complete(chat_request()).await {
        Err(err) => err,
        Ok(_) => panic!("451 must fail"),
    };
    assert!(
        matches!(err, ProviderError::RegionBlocked { ref provider } if provider == "Devin"),
        "{err:?}"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "catalog geo block must stop before GetChatMessage"
    );
    server.abort();
}

#[tokio::test]
async fn devin_header_timeout_fails_with_clear_no_response_and_retries() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            hits_srv.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                // Accept connection and read request, never answer.
                tokio::time::sleep(Duration::from_secs(30)).await;
            });
        }
    });

    let provider = make_devin(&format!("http://127.0.0.1:{port}"), false, 1, 1);
    let err = match provider.complete(chat_request()).await {
        Err(err) => err,
        Ok(_) => panic!("silent server must time out"),
    };
    assert!(
        matches!(
            err,
            ProviderError::NoResponse {
                ref provider,
                stage: ResponseStage::Headers,
                secs: 1,
            } if provider == "Devin"
        ),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        "no response from Devin: no response headers within 1s"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2, "1 initial + 1 retry");
    server.abort();
}

#[tokio::test]
async fn devin_first_byte_timeout_fails_with_clear_no_response() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let _ = socket.read(&mut buf).await;
        let _ = socket
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/connect+proto\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n")
            .await;
        let _ = socket.flush().await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    let provider = make_devin(&format!("http://127.0.0.1:{port}"), false, 0, 1);
    let mut stream = provider
        .complete(chat_request())
        .await
        .expect("headers arrived");
    let err = stream
        .next()
        .await
        .expect("error item")
        .expect_err("first byte must time out");
    assert!(
        matches!(
            err,
            ProviderError::NoResponse {
                ref provider,
                stage: ResponseStage::FirstByte,
                secs: 1,
            } if provider == "Devin"
        ),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        "no response from Devin: no first byte within 1s"
    );
    server.abort();
}

#[tokio::test]
async fn devin_unary_timeout_fails_on_silent_server() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    let http =
        pled_harness_net::HttpClient::build(&pled_harness_net::ProxySetting::Disabled, |b| b)
            .expect("http client");
    let client = ConnectClient::new(http, format!("http://127.0.0.1:{port}"), "k", "t", vec![]);
    let err = client
        .unary_with_timeout(
            "/exa.api_server_pb.ApiServerService/GetCliModelConfigs",
            b"",
            Duration::from_millis(200),
        )
        .await
        .expect_err("unary must time out");
    assert!(
        matches!(
            err,
            ProviderError::NoResponse {
                stage: ResponseStage::Headers,
                ..
            }
        ),
        "{err:?}"
    );
    server.abort();
}
