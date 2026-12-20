//! Tests for [`error_body_message`]: JSON error shapes, plain text, HTML, caps.

use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{
    CATALOG_READ_TIMEOUT, error_body_message, read_catalog_body, read_catalog_body_with_timeout,
    read_response_body_with_limits, truncate_bytes,
};
use crate::ProviderError;

#[test]
fn test_anthropic_error_shape() {
    let body = r#"{"type":"error","error":{"type":"invalid_request_error","message":"messages: text content is empty"}}"#;
    assert_eq!(
        error_body_message(body),
        "invalid_request_error: messages: text content is empty"
    );
}

#[test]
fn test_openai_error_shape() {
    let body =
        r#"{"error":{"message":"Invalid model specified: foo","type":"invalid_request_error"}}"#;
    assert_eq!(
        error_body_message(body),
        "invalid_request_error: Invalid model specified: foo"
    );
}

#[test]
fn test_error_code_prefixes_when_no_type() {
    let body = r#"{"error":{"code":"invalid_api_key","message":"Incorrect API key"}}"#;
    assert_eq!(
        error_body_message(body),
        "invalid_api_key: Incorrect API key"
    );
}

#[test]
fn test_error_message_without_type() {
    let body = r#"{"error":{"message":"quota exceeded"}}"#;
    assert_eq!(error_body_message(body), "quota exceeded");
}

#[test]
fn test_type_equal_to_message_not_duplicated() {
    let body = r#"{"error":{"type":"oops","message":"oops"}}"#;
    assert_eq!(error_body_message(body), "oops");
}

#[test]
fn test_flat_message() {
    let body = r#"{"message":"model not found"}"#;
    assert_eq!(error_body_message(body), "model not found");
}

#[test]
fn test_error_as_string() {
    let body = r#"{"error":"invalid_grant"}"#;
    assert_eq!(error_body_message(body), "invalid_grant");
}

#[test]
fn test_error_string_with_description() {
    let body = r#"{"error":"invalid_grant","error_description":"Session expired"}"#;
    assert_eq!(error_body_message(body), "invalid_grant: Session expired");
}

#[test]
fn test_detail_fallback() {
    let body = r#"{"detail":"Not authenticated"}"#;
    assert_eq!(error_body_message(body), "Not authenticated");
}

#[test]
fn test_error_description_fallback() {
    let body = r#"{"error":{"description":"token revoked"}}"#;
    assert_eq!(error_body_message(body), "token revoked");
}

#[test]
fn test_plain_text_passthrough() {
    assert_eq!(error_body_message("rate limited"), "rate limited");
}

#[test]
fn test_html_page_capped_not_parsed() {
    let body = "<html><body><h1>502 Bad Gateway</h1><p>nginx</p></body></html>";
    assert_eq!(error_body_message(body), body);
}

#[test]
fn test_empty_body() {
    assert_eq!(error_body_message(""), "(empty response body)");
    assert_eq!(error_body_message("   \n\t "), "(empty response body)");
}

#[test]
fn test_json_array_returns_raw() {
    let body = r#"[{"error":{"message":"hidden"}}]"#;
    assert_eq!(error_body_message(body), body);
}

#[test]
fn test_json_string_unquoted() {
    assert_eq!(error_body_message("\"plain string\""), "plain string");
}

#[test]
fn test_json_scalar_returns_raw() {
    assert_eq!(error_body_message("42"), "42");
    assert_eq!(error_body_message("null"), "null");
}

#[test]
fn test_non_string_error_message_level_skipped() {
    // `error.message` being an object must not be serialized — the next
    // fallback level (`detail` here) wins instead.
    let body = r#"{"error":{"message":{"nested":true}},"detail":"readable"}"#;
    assert_eq!(error_body_message(body), "readable");
}

#[test]
fn test_unknown_json_object_returns_raw() {
    let body = r#"{"foo":"bar","n":1}"#;
    assert_eq!(error_body_message(body), body);
}

#[test]
fn test_long_body_capped_at_char_boundary() {
    let body = "x".repeat(500);
    let out = error_body_message(&body);
    assert_eq!(out.chars().count(), 301);
    assert!(out.ends_with('…'));

    // Multibyte chars must not be split.
    let body = "ю".repeat(400);
    let out = error_body_message(&body);
    assert_eq!(out.chars().count(), 301);
    assert!(out.ends_with('…'));
}

#[test]
fn test_long_extracted_message_capped() {
    let long = "y".repeat(400);
    let body = format!(r#"{{"error":{{"message":"{long}"}}}}"#);
    let out = error_body_message(&body);
    assert_eq!(out.chars().count(), 301);
    assert!(out.ends_with('…'));
}

#[test]
fn test_extracted_message_is_trimmed() {
    let body = r#"{"error":{"message":"  spaced out  "}}"#;
    assert_eq!(error_body_message(body), "spaced out");
}

async fn serve_raw(raw: Vec<u8>, stall: bool) -> (reqwest::Response, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let task = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match socket.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => request.extend_from_slice(&buf[..n]),
            }
        }
        let _ = socket.write_all(&raw).await;
        let _ = socket.flush().await;
        if stall {
            tokio::time::sleep(Duration::from_secs(30)).await;
        } else {
            let _ = socket.shutdown().await;
        }
    });
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("client")
        .get(format!("http://{addr}/models"))
        .send()
        .await
        .expect("response");
    (response, task)
}

#[tokio::test]
async fn test_response_body_bytes_are_bounded() {
    assert!(truncate_bytes("ю", 1).is_empty());

    let raw = b"HTTP/1.1 500 Internal Server Error\r\nTransfer-Encoding: chunked\r\n\r\n\
                3\r\nabc\r\n7\r\ndefghij\r\n0\r\n\r\n"
        .to_vec();
    let (mut response, server) = serve_raw(raw, false).await;
    let body = read_response_body_with_limits(&mut response, 5, Duration::from_secs(5)).await;
    server.abort();
    assert_eq!(body, "abcde");
    assert!(body.len() <= 5);
}

#[tokio::test]
async fn test_response_body_with_limits_times_out_on_stalled_server() {
    let raw = b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 1000\r\n\r\npartial".to_vec();
    let (mut response, server) = serve_raw(raw, true).await;
    let started = Instant::now();
    let body =
        read_response_body_with_limits(&mut response, 1024, Duration::from_millis(100)).await;
    let elapsed = started.elapsed();
    server.abort();

    assert!(body.starts_with("partial "), "{body}");
    assert!(body.contains("timed out"), "{body}");
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
}

#[tokio::test]
async fn test_read_catalog_body_times_out_on_stalled_server() {
    assert_eq!(CATALOG_READ_TIMEOUT, Duration::from_secs(30));

    let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                Content-Length: 1000\r\n\r\n{\"data\":["
        .to_vec();
    let (mut response, server) = serve_raw(raw, true).await;
    let started = Instant::now();
    let err = read_catalog_body_with_timeout(&mut response, Duration::from_millis(100))
        .await
        .expect_err("stalled catalog endpoint must time out");
    let elapsed = started.elapsed();
    server.abort();

    assert!(
        matches!(&err, ProviderError::Transport(message) if message.contains("timed out")),
        "expected Transport timeout, got {err:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "stalled catalog read must stop at deadline, took {elapsed:?}"
    );
}

#[tokio::test]
async fn test_read_catalog_body_reads_valid_body_and_rejects_oversized() {
    let ok_body = r#"{"data":[{"id":"m1"}]}"#;
    let ok_raw = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{ok_body}",
        ok_body.len()
    )
    .into_bytes();
    let (mut ok_response, server) = serve_raw(ok_raw, false).await;
    let text = read_catalog_body(&mut ok_response)
        .await
        .expect("valid catalog");
    server.abort();
    assert_eq!(text, ok_body);

    let too_big = pled_harness_net::MAX_CATALOG_BODY_BYTES + 1;
    let big_raw = format!("HTTP/1.1 200 OK\r\nContent-Length: {too_big}\r\n\r\n").into_bytes();
    let (mut big_response, server) = serve_raw(big_raw, true).await;
    let err = read_catalog_body(&mut big_response)
        .await
        .expect_err("oversized catalog must fail");
    server.abort();
    assert!(
        matches!(err, ProviderError::Malformed(_)),
        "expected Malformed for oversized catalog, got {err:?}"
    );
}
