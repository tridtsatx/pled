use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

#[test]
fn parses_moonshot_balance_and_currency() {
    assert_eq!(currency_for_base("https://api.moonshot.ai/v1"), "USD");
    assert_eq!(currency_for_base("https://api.moonshot.cn/v1"), "CNY");

    let body = json!({
        "code": 0,
        "status": true,
        "scode": "0x0",
        "data": {
            "available_balance": 49.58894,
            "voucher_balance": 46.58893,
            "cash_balance": 3.00001
        }
    });
    let info = parse_balance(&body, "USD").expect("parse");
    assert_eq!(info.currency, "USD");
    assert!((info.available.unwrap() - 49.58894).abs() < 1e-6);
    assert_eq!(info.note.as_deref(), Some("cash 3.00, voucher 46.59"));
}

#[test]
fn rejects_error_status_or_code() {
    assert!(parse_balance(&json!({"status": false, "code": 1, "data": {}}), "USD").is_err());
    assert!(
        parse_balance(
            &json!({"status": true, "code": 400, "data": {"available_balance": 1.0}}),
            "USD"
        )
        .is_err()
    );
}

#[tokio::test]
async fn fetch_hits_users_me_balance() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let n = socket.read(&mut buf).await.unwrap();
        let req = String::from_utf8_lossy(&buf[..n]);
        assert!(req.starts_with("GET /v1/users/me/balance "), "{req}");
        let body = r#"{"code":0,"status":true,"data":{"available_balance":12.5,"cash_balance":12.5,"voucher_balance":0.0}}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let client = reqwest::Client::new();
    let url = balance_url(&format!("http://127.0.0.1:{port}/v1"));
    let info = fetch(&client, &url, "sk-ms-test", "CNY")
        .await
        .expect("fetch");
    server.await.unwrap();
    assert_eq!(info.currency, "CNY");
    assert_eq!(info.available, Some(12.5));
}
