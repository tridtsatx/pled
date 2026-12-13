use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::classify_http_error;
use crate::{ProviderError, ResponseStage};

async fn read_request(socket: &mut TcpStream) {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let Ok(n) = socket.read(&mut buf).await else {
            return;
        };
        if n == 0 {
            return;
        }
        raw.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&raw).to_ascii_lowercase();
        let Some(head_end) = text.find("\r\n\r\n") else {
            continue;
        };
        let content_length = text[..head_end]
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if raw.len() >= head_end + 4 + content_length {
            return;
        }
    }
}

#[test]
fn test_status_classification_is_shared_by_every_transport() {
    let body = r#"{"error":{"message":"quota exceeded"}}"#;
    assert!(matches!(
        classify_http_error(401, body),
        ProviderError::Auth(message) if message.contains("quota exceeded")
    ));
    assert!(matches!(
        classify_http_error(403, body),
        ProviderError::Auth(_)
    ));
    assert!(matches!(
        classify_http_error(429, body),
        ProviderError::RateLimited(message) if message == "quota exceeded"
    ));
    assert!(matches!(
        classify_http_error(529, body),
        ProviderError::RateLimited(message) if message.starts_with("overloaded:")
    ));
    assert!(matches!(
        classify_http_error(500, body),
        ProviderError::Http { status: 500, message } if message == "quota exceeded"
    ));
    assert!(matches!(
        classify_http_error(400, "not json at all"),
        ProviderError::Http { status: 400, message } if message == "not json at all"
    ));
}

#[test]
fn context_overflow_from_http_rejections_is_not_a_transport_retry() {
    for (status, body) in [
        (
            400,
            r#"{"error":{"message":"Your input exceeds the context window of this model.","type":"invalid_request_error","param":"input","code":"context_length_exceeded"}}"#,
        ),
        (
            400,
            r#"{"error":{"code":"context_window_exceeded","message":"Reduce the input."}}"#,
        ),
        (
            400,
            r#"{"error":{"type":"invalid_request_error","message":"This model's maximum context length is 8192 tokens. However, you requested 9000 tokens."}}"#,
        ),
        (
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 201135 tokens > 200000 maximum"}}"#,
        ),
        (
            413,
            r#"{"type":"error","error":{"type":"request_too_large","message":"Request exceeds the maximum size"}}"#,
        ),
        (
            400,
            r#"{"error":{"code":400,"message":"The input token count (1087336) exceeds the maximum number of tokens allowed (1048576).","status":"INVALID_ARGUMENT"}}"#,
        ),
        (400, r#"{"error":{"code":"context_length_exceeded"}}"#),
        (413, "Prompt is too long for the context window"),
    ] {
        let err = classify_http_error(status, body);
        assert!(
            matches!(err, ProviderError::ContextLength(_)),
            "{body}: {err:?}"
        );
        assert!(!err.is_retryable());
    }
}

#[test]
fn context_overflow_does_not_swallow_unrelated_rejections() {
    for (status, body) in [
        (413, "nginx: 413 Request Entity Too Large"),
        (
            400,
            r#"{"error":{"status":"INVALID_ARGUMENT","code":400,"message":"The requested output token count exceeds the maximum number of tokens allowed."}}"#,
        ),
        (
            400,
            r#"{"error":{"code":"invalid_api_key","message":"prompt is too long"}}"#,
        ),
        (
            400,
            r#"{"error":{"message":"max_tokens must be positive","type":"invalid_request_error"}}"#,
        ),
        (
            500,
            r#"{"error":{"code":"context_length_exceeded","message":"busy"}}"#,
        ),
    ] {
        assert!(
            matches!(classify_http_error(status, body), ProviderError::Http { status: s, .. } if s == status),
            "{body}"
        );
    }
}

#[test]
fn test_opencode_free_usage_limit_is_terminal_not_a_rate_limit() {
    let body = r#"{"type":"error","error":{"type":"FreeUsageLimitError","message":"Free usage limit reached. Add credits to continue."}}"#;
    let err = classify_http_error(429, body);
    assert!(matches!(
        &err,
        ProviderError::UsageLimit { message, resets_at: None }
            if message == "Free usage limit reached. Add credits to continue."
    ));
    assert!(!err.is_retryable());
    // The OpenCode Go plan's spent window (seen as a 25-minute retry loop in the bench).
    let go = r#"{"type":"error","error":{"type":"GoUsageLimitError","message":"OpenCode Go usage limit reached (monthly, resets in 4 days)"}}"#;
    let err = classify_http_error(429, go);
    assert!(matches!(&err, ProviderError::UsageLimit { .. }), "{err:?}");
    assert!(!err.is_retryable());
    // Any other 429 stays a retryable rate limit.
    let other = r#"{"type":"error","error":{"type":"RateLimitError","message":"slow down"}}"#;
    assert!(matches!(
        classify_http_error(429, other),
        ProviderError::RateLimited(_)
    ));
}

/// OpenAI's `insufficient_quota` (as `type` or as `code`): a monthly plan spent
/// for weeks must fail the turn at once, not retry for half an hour.
#[test]
fn test_insufficient_quota_is_terminal_not_a_rate_limit() {
    let text = "Your token-plan 1-month quota has been exhausted. The quota will reset at 01-09 16:00:00 UTC.";
    for body in [
        format!(r#"{{"error":{{"type":"insufficient_quota","message":"{text}"}}}}"#),
        format!(r#"{{"error":{{"code":"insufficient_quota","message":"{text}"}}}}"#),
    ] {
        let err = classify_http_error(429, &body);
        assert!(
            matches!(&err, ProviderError::UsageLimit { message, resets_at: None } if message == text),
            "{body}: {err:?}"
        );
        assert!(!err.is_retryable());
    }
}

#[tokio::test]
async fn test_retry_after_header_is_read_from_the_response() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        read_request(&mut socket).await;
        let body = r#"{"error":{"message":"slow down"}}"#;
        let response = format!(
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 3\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.flush().await;
    });

    let response = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/models"))
        .send()
        .await
        .expect("response");
    assert_eq!(
        crate::retry::retry_after_from_response(&response),
        Some(Duration::from_secs(3))
    );
    server.abort();
}

/// An error response that keeps streaming must not be able to hold a request
/// hostage: the body is capped and the read is on a deadline, so `complete`
/// reports the failure instead of waiting for a gateway that never stops.
#[tokio::test]
async fn test_error_body_read_is_capped_and_bounded_in_time() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        read_request(&mut socket).await;
        let head = "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: 50000000\r\nConnection: close\r\n\r\n";
        let _ = socket.write_all(head.as_bytes()).await;
        let chunk = "x".repeat(64 * 1024);
        for _ in 0..16 {
            if socket.write_all(chunk.as_bytes()).await.is_err() {
                return;
            }
        }
        let _ = socket.flush().await;
        // Never finish the declared body.
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    let client = reqwest::Client::new();
    let mut response = client
        .get(format!("http://127.0.0.1:{port}/chat/completions"))
        .send()
        .await
        .expect("headers arrive");
    let started = Instant::now();
    let body = crate::error_body::read_response_body_with_limits(
        &mut response,
        crate::error_body::MAX_ERROR_BODY_BYTES,
        Duration::from_millis(200),
    )
    .await;
    let elapsed = started.elapsed();

    assert!(
        body.len() <= crate::error_body::MAX_ERROR_BODY_BYTES,
        "read {} bytes",
        body.len()
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "the read must stop at its deadline, took {elapsed:?}"
    );
    server.abort();
}

#[test]
fn test_region_block_is_distinct_from_auth_for_403_region_and_451() {
    let region_403 = r#"{"error":{"message":"Provider is not available in your region."}}"#;
    let err = classify_http_error(403, region_403);
    assert!(
        matches!(err, ProviderError::RegionBlocked { .. }),
        "{err:?}"
    );
    assert!(!err.is_retryable());

    let http_451 = classify_http_error(451, "Unavailable For Legal Reasons");
    assert!(
        matches!(http_451, ProviderError::RegionBlocked { .. }),
        "{http_451:?}"
    );
    assert!(!http_451.is_retryable());

    // Plain 403 without region wording remains Auth.
    let plain_403 = classify_http_error(403, r#"{"error":{"message":"invalid api key"}}"#);
    assert!(matches!(plain_403, ProviderError::Auth(_)), "{plain_403:?}");
}

#[tokio::test]
async fn test_post_with_retries_times_out_when_server_accepts_and_never_answers() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let accepts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let accepts_srv = std::sync::Arc::clone(&accepts);
    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            accepts_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(async move {
                read_request(&mut socket).await;
                tokio::time::sleep(Duration::from_secs(30)).await;
            });
        }
    });

    let client =
        pled_harness_net::HttpClient::build(&pled_harness_net::ProxySetting::Disabled, |b| b)
            .expect("http client");
    let url = format!("http://127.0.0.1:{port}/chat/completions");
    let body = bytes::Bytes::from_static(b"{}");
    let post = super::HttpPost {
        label: "test",
        client: &client,
        url: &url,
        api_key: None,
        headers: &[],
        body: &body,
        stream_idle_secs: 1,
        effort: pled_harness_types::Effort::Medium,
        backoff_base: Duration::from_millis(5),
        classify: None,
    };
    let governor = crate::governor::governor_for(&url, None, &[]);
    let mut budget = crate::RetryBudget::new(1);

    let err = match super::post_with_retries(&post, &governor, &mut budget).await {
        Err(err) => err,
        Ok(_) => panic!("silent server must time out"),
    };
    assert!(
        matches!(
            err,
            ProviderError::NoResponse {
                stage: ResponseStage::Headers,
                secs: 1,
                ..
            }
        ),
        "expected NoResponse(Headers, 1s), got {err:?}"
    );
    assert_eq!(
        accepts.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "1 initial attempt + 1 retry"
    );
    server.abort();
}
