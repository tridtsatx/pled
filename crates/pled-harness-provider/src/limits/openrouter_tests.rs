use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

#[test]
fn parses_credits_balance() {
    let body = json!({
        "data": {
            "total_credits": 100.5,
            "total_usage": 25.75
        }
    });
    let info = parse_balance(&body).expect("parse");
    assert_eq!(info.currency, "USD");
    assert_eq!(info.total, Some(100.5));
    assert_eq!(info.used, Some(25.75));
    assert_eq!(info.available, Some(74.75));
    assert_eq!(info.note, None);
}

#[test]
fn rejects_missing_fields() {
    assert!(parse_balance(&json!({})).is_err());
    assert!(parse_balance(&json!({"data": {"total_credits": 10.0}})).is_err());
    assert!(parse_balance(&json!({"data": {"total_usage": 1.0}})).is_err());
}

#[tokio::test]
async fn fetch_sends_bearer_and_parses_response() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let n = socket.read(&mut buf).await.unwrap();
        let req = String::from_utf8_lossy(&buf[..n]);
        assert!(req.starts_with("GET /api/v1/credits "), "{req}");
        assert!(
            req.to_ascii_lowercase()
                .contains("authorization: bearer sk-or-test"),
            "{req}"
        );
        let body = r#"{"data":{"total_credits":42.0,"total_usage":12.5}}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let client = reqwest::Client::new();
    let url = balance_url(&format!("http://127.0.0.1:{port}/api/v1"));
    let info = fetch(&client, &url, "sk-or-test").await.expect("fetch");
    server.await.unwrap();
    assert_eq!(info.available, Some(29.5));
}
