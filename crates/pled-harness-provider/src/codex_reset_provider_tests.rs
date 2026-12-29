//! The saved usage resets as the Codex provider serves them, against a mock backend,
//! and the usage-limit 429 that makes a turn want one.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pled_harness_types::{Message, ProviderConfig, ProviderDefaults};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::codex::{Codex, CodexAuth, CodexOAuthTokens};
use crate::{CompletionRequest, Provider, ProviderError, shared};

fn provider(auth: CodexAuth, base_url: &str) -> Codex {
    let cfg = ProviderConfig {
        base_url: base_url.to_string(),
        ..ProviderConfig::default()
    };
    Codex::new(
        "openai",
        cfg,
        ProviderDefaults::default(),
        Some(auth),
        BTreeMap::new(),
    )
    .expect("valid provider")
}

fn oauth() -> CodexAuth {
    CodexAuth::OAuth(CodexOAuthTokens {
        access_token: "tok".into(),
        refresh_token: None,
        id_token: None,
        account_id: Some("acct-9".into()),
    })
}

const LIST: &str = r#"{"available_count":2,"credits":[
  {"id":"late","status":"available","expires_at":"2026-12-20T00:00:00Z"},
  {"id":"soon","status":"available","expires_at":"2026-12-12T00:00:00Z"}]}"#;

/// A backend serving the list on GET and `consume_reply` on POST `…/consume`;
/// the requests it saw are collected.
async fn backend(consume_reply: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = vec![0u8; 8192];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            let text = String::from_utf8_lossy(&buf[..n]).into_owned();
            let consume = text.starts_with("POST ") && text.contains("/consume");
            let usage = text.contains("/wham/usage");
            if let Ok(mut log) = log.lock() {
                log.push(text);
            }
            let body = if consume {
                consume_reply
            } else if usage {
                r#"{"rate_limit":{"primary_window":{"used_percent":25.0,"limit_window_seconds":18000,"reset_at":1797033600},"secondary_window":null}}"#
            } else {
                LIST
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
        }
    });
    (format!("http://127.0.0.1:{port}/backend-api"), seen)
}

#[tokio::test]
async fn an_oauth_provider_lists_its_credits() {
    let (base, _seen) = backend("{}").await;
    let codex = provider(oauth(), "").with_resets_base(base);
    let list = codex.reset_credits().await.unwrap().expect("supported");
    assert_eq!(list.provider, "openai");
    assert_eq!(list.available, 2);
    assert_eq!(list.credits[0].id, "soon");
}

#[tokio::test]
async fn fetch_rate_limits_uses_wham_usage_for_oauth_only() {
    let (base, seen) = backend("{}").await;
    let oauth_codex = provider(oauth(), "").with_resets_base(base.clone());
    let windows = oauth_codex
        .fetch_rate_limits()
        .await
        .expect("ok")
        .expect("oauth windows");
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "5h");
    assert!((windows[0].utilization - 0.25).abs() < 1e-9);
    assert_eq!(windows[0].resets_at, Some(1_797_033_600));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("/wham/usage"))
    );

    let key_codex = provider(CodexAuth::api_key("sk"), "").with_resets_base(base);
    assert_eq!(key_codex.fetch_rate_limits().await.expect("ok"), None);
}

#[tokio::test]
async fn an_api_key_has_no_credits_and_calls_nothing() {
    let (base, seen) = backend("{}").await;
    let codex = provider(CodexAuth::api_key("sk"), "").with_resets_base(base);
    assert!(!codex.has_reset_credits());
    assert!(provider(oauth(), "").has_reset_credits());
    assert_eq!(codex.reset_credits().await.unwrap(), None);
    assert_eq!(codex.redeem_reset_credit(None).await.unwrap(), None);
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn redeeming_without_an_id_spends_the_soonest_credit() {
    let (base, seen) = backend(r#"{"code":"reset"}"#).await;
    let codex = provider(oauth(), "").with_resets_base(base);
    let redeemed = codex.redeem_reset_credit(None).await.unwrap().unwrap();
    assert!(redeemed.ok);
    assert_eq!(redeemed.code, "reset");
    assert_eq!(redeemed.provider, "openai");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "one list, one consume");
    let consume = &seen[1];
    assert!(consume.contains("\"credit_id\":\"soon\""), "{consume}");
    assert!(consume.contains("\"account_id\":\"acct-9\""), "{consume}");
}

#[tokio::test]
async fn redeeming_a_named_credit_skips_the_list() {
    let (base, seen) = backend(r#"{"code":"already_redeemed"}"#).await;
    let codex = provider(oauth(), "").with_resets_base(base);
    let redeemed = codex
        .redeem_reset_credit(Some("late"))
        .await
        .unwrap()
        .unwrap();
    assert!(!redeemed.ok);
    assert_eq!(redeemed.code, "already_redeemed");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains("\"credit_id\":\"late\""));
}

#[tokio::test]
async fn a_usage_limit_429_is_one_request_and_names_the_reset_time() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            let body = r#"{"error":{"type":"usage_limit_reached","message":"The usage limit has been reached","resets_at":1797033600}}"#;
            let resp = format!(
                "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
        }
    });
    let codex = provider(
        CodexAuth::api_key("key"),
        &format!("http://127.0.0.1:{port}"),
    );
    let req = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "gpt-5.1-codex".to_string(),
        system_static: String::new(),
        system_dynamic: String::new(),
        messages: shared(vec![Message::user("Hi")]),
        tools: vec![],
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };
    let result = codex.complete(req).await;
    server.abort();
    match result {
        Err(ProviderError::UsageLimit { message, resets_at }) => {
            assert_eq!(message, "The usage limit has been reached");
            assert_eq!(resets_at, Some(1_797_033_600));
        }
        Err(other) => panic!("expected UsageLimit, got {other:?}"),
        Ok(_) => panic!("expected UsageLimit, got a stream"),
    }
    assert_eq!(
        accepted.load(Ordering::SeqCst),
        1,
        "a usage limit is not retried"
    );
}

#[test]
fn a_usage_limit_is_not_retryable_and_reads_as_a_rate_limit() {
    let err = ProviderError::UsageLimit {
        message: "The usage limit has been reached".into(),
        resets_at: None,
    };
    assert!(!err.is_retryable());
    assert_eq!(err.kind(), "provider_usage_limit");
    assert!(err.to_string().starts_with("rate limited:"));
}
