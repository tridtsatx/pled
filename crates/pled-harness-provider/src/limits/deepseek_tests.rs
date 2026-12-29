use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

#[test]
fn prefers_usd_and_notes_breakdown_and_other_currencies() {
    let body = json!({
        "is_available": true,
        "balance_infos": [
            {
                "currency": "CNY",
                "total_balance": "110.00",
                "granted_balance": "10.00",
                "topped_up_balance": "100.00"
            },
            {
                "currency": "USD",
                "total_balance": "11.50",
                "granted_balance": "1.50",
                "topped_up_balance": "10.00"
            }
        ]
    });
    let info = parse_balance(&body).expect("parse");
    assert_eq!(info.currency, "USD");
    assert_eq!(info.available, Some(11.5));
    assert_eq!(
        info.note.as_deref(),
        Some("granted 1.50, topped up 10.00 · CNY 110.00")
    );
}

#[test]
fn marks_unavailable_account_and_strips_v1_suffix() {
    assert_eq!(
        balance_url("https://api.deepseek.com/v1"),
        "https://api.deepseek.com/user/balance"
    );
    let body = json!({
        "is_available": false,
        "balance_infos": [{"currency": "CNY", "total_balance": "0.00"}]
    });
    let info = parse_balance(&body).expect("parse");
    assert_eq!(info.currency, "CNY");
    assert_eq!(info.available, Some(0.0));
    assert_eq!(info.note.as_deref(), Some("unavailable"));
}

#[tokio::test]
async fn fetch_hits_user_balance_endpoint() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let n = socket.read(&mut buf).await.unwrap();
        let req = String::from_utf8_lossy(&buf[..n]);
        assert!(req.starts_with("GET /user/balance "), "{req}");
        let body = r#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"5.25","granted_balance":"0.25","topped_up_balance":"5.00"}]}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let client = reqwest::Client::new();
    let url = balance_url(&format!("http://127.0.0.1:{port}"));
    let info = fetch(&client, &url, "sk-ds-test").await.expect("fetch");
    server.await.unwrap();
    assert_eq!(info.available, Some(5.25));
}
