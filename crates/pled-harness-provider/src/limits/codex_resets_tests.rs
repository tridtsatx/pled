use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::*;

fn client() -> HttpClient {
    HttpClient::from_client(reqwest::Client::new())
}

fn auth() -> ResetAuth {
    ResetAuth {
        access_token: "tok-secret".into(),
        account_id: Some("acct-1".into()),
    }
}

/// Answers one request with `status` and `body`; the join handle yields the raw
/// request (head and body) the server saw. Returns the base URL to call.
async fn serve(status: &'static str, body: &'static str) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = socket.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&raw).to_ascii_lowercase();
            let Some(head_end) = text.find("\r\n\r\n") else {
                continue;
            };
            let length = text[..head_end]
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if raw.len() >= head_end + 4 + length {
                break;
            }
        }
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.flush().await;
        String::from_utf8_lossy(&raw).into_owned()
    });
    (format!("http://127.0.0.1:{port}/backend-api"), handle)
}

const LIST: &str = r#"{
  "available_count": 2,
  "credits": [
    {"id": "late", "status": "available", "expires_at": "2026-12-20T00:00:00Z"},
    {"id": "spent", "status": "redeemed", "expires_at": "2026-12-11T00:00:00Z"},
    {"id": "undated", "status": "available"},
    {"id": "soon", "status": "available", "expires_at": "2026-12-12T00:00:00Z"},
    {"status": "available"}
  ]
}"#;

#[tokio::test]
async fn list_sends_the_account_and_orders_by_expiry() {
    let (base, request) = serve("200 OK", LIST).await;
    let got = list(&client(), &base, &auth(), "openai").await.unwrap();
    let raw = request.await.unwrap().to_ascii_lowercase();
    assert!(raw.starts_with("get /backend-api/wham/rate-limit-reset-credits "));
    assert!(raw.contains("authorization: bearer tok-secret"));
    assert!(raw.contains("chatgpt-account-id: acct-1"));

    assert!(got.supported);
    assert_eq!(got.provider, "openai");
    assert_eq!(got.available, 2);
    let ids: Vec<&str> = got.credits.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["soon", "late", "undated"]);
    assert_eq!(got.nearest_expiry(), Some(1_797_033_600));
}

#[tokio::test]
async fn list_counts_the_available_credits_when_the_reply_gives_no_count() {
    let body = r#"{"credits": [{"id": "a"}, {"id": "b", "status": "redeemed"}]}"#;
    let (base, _request) = serve("200 OK", body).await;
    let got = list(&client(), &base, &auth(), "openai").await.unwrap();
    assert_eq!(got.available, 1);
    assert_eq!(got.credits.len(), 1);
}

#[tokio::test]
async fn list_maps_refusals_and_garbage_to_errors_without_the_token() {
    let (base, _request) = serve("401 Unauthorized", r#"{"error":{"message":"expired"}}"#).await;
    let err = list(&client(), &base, &auth(), "openai").await.unwrap_err();
    assert!(matches!(err, ProviderError::Auth(_)), "{err}");
    assert!(!err.to_string().contains("tok-secret"));

    let (base, _request) = serve("200 OK", "[]").await;
    let err = list(&client(), &base, &auth(), "openai").await.unwrap_err();
    assert!(matches!(err, ProviderError::Malformed(_)), "{err}");

    let (base, _request) = serve("200 OK", "not json").await;
    let err = list(&client(), &base, &auth(), "openai").await.unwrap_err();
    assert!(matches!(err, ProviderError::Malformed(_)), "{err}");
}

#[tokio::test]
async fn a_dead_server_is_a_transport_error_not_a_panic() {
    // Nothing listens on this port any more.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let base = format!("http://127.0.0.1:{port}");
    assert!(matches!(
        list(&client(), &base, &auth(), "openai").await,
        Err(ProviderError::Transport(_))
    ));
    assert!(matches!(
        consume(&client(), &base, &auth(), "c", "r").await,
        Err(ProviderError::Transport(_))
    ));
}

#[tokio::test]
async fn consume_posts_the_credit_with_an_idempotency_key() {
    let (base, request) = serve("200 OK", r#"{"code":"reset"}"#).await;
    let got = consume(&client(), &base, &auth(), "credit-7", "req-1")
        .await
        .unwrap();
    assert_eq!(
        got,
        Consumed {
            ok: true,
            code: "reset".into(),
            status: 200
        }
    );
    let raw = request.await.unwrap();
    let lower = raw.to_ascii_lowercase();
    assert!(lower.starts_with("post /backend-api/wham/rate-limit-reset-credits/consume "));
    assert!(lower.contains("authorization: bearer tok-secret"));
    assert!(lower.contains("chatgpt-account-id: acct-1"));
    let body: serde_json::Value =
        serde_json::from_str(raw.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(
        body,
        json!({"credit_id": "credit-7", "redeem_request_id": "req-1", "account_id": "acct-1"})
    );
}

#[tokio::test]
async fn consume_omits_an_unknown_account() {
    let (base, request) = serve("200 OK", "{}").await;
    let anonymous = ResetAuth {
        account_id: None,
        ..auth()
    };
    consume(&client(), &base, &anonymous, "c", "r")
        .await
        .unwrap();
    let raw = request.await.unwrap();
    assert!(!raw.to_ascii_lowercase().contains("chatgpt-account-id"));
    assert!(!raw.contains("account_id"));
}

#[tokio::test]
async fn consume_reports_a_business_refusal_by_its_code() {
    let (base, _request) = serve("200 OK", r#"{"code":"nothing_to_reset"}"#).await;
    let got = consume(&client(), &base, &auth(), "c", "r").await.unwrap();
    assert!(!got.ok);
    assert_eq!(got.code, "nothing_to_reset");

    let (base, _request) = serve("409 Conflict", r#"{"code":"already_redeemed"}"#).await;
    let got = consume(&client(), &base, &auth(), "c", "r").await.unwrap();
    assert!(!got.ok);
    assert_eq!(got.code, "already_redeemed");
    assert_eq!(got.status, 409);
}

#[test]
fn a_reply_without_a_code_is_judged_by_its_status() {
    assert_eq!(consumed_from(200, true, None).code, "reset");
    assert!(consumed_from(200, true, Some(json!({}))).ok);
    let refused = consumed_from(502, false, Some(json!("html")));
    assert!(!refused.ok);
    assert_eq!(refused.code, "http_502");
}

#[test]
fn credits_sort_soonest_first_with_undated_last() {
    let mut credits = vec![
        ResetCredit {
            id: "undated".into(),
            expires_at: None,
        },
        ResetCredit {
            id: "late".into(),
            expires_at: Some(900),
        },
        ResetCredit {
            id: "soon".into(),
            expires_at: Some(100),
        },
    ];
    sort_by_expiry(&mut credits);
    let ids: Vec<&str> = credits.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["soon", "late", "undated"]);
}

#[test]
fn a_usage_limit_body_gives_its_message_and_reset_time() {
    let body = r#"{"error":{"type":"usage_limit_reached","message":"The usage limit has been reached","plan_type":"plus","resets_at":1797033600}}"#;
    assert_eq!(
        usage_limit_from_body(body, 0),
        Some((
            "The usage limit has been reached".to_string(),
            Some(1_797_033_600)
        ))
    );
    // A relative reset is anchored at `now`; a missing message gets the stock one.
    let relative = r#"{"error":{"type":"usage_limit_reached","resets_in_seconds":3600}}"#;
    assert_eq!(
        usage_limit_from_body(relative, 1_000),
        Some(("The usage limit has been reached".to_string(), Some(4_600)))
    );
    let none = r#"{"error":{"type":"usage_limit_reached"}}"#;
    assert_eq!(usage_limit_from_body(none, 0).map(|(_, at)| at), Some(None));
}

#[test]
fn other_429_bodies_are_not_usage_limits() {
    assert_eq!(
        usage_limit_from_body(r#"{"error":{"type":"usage_not_included"}}"#, 0),
        None
    );
    assert_eq!(
        usage_limit_from_body(r#"{"error":{"message":"slow down"}}"#, 0),
        None
    );
    assert_eq!(usage_limit_from_body("overloaded", 0), None);
}
