use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use pled_harness_types::{ProviderConfig, ProviderDefaults};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{MAX_INPUT_CHARS, MAX_INPUTS_PER_REQUEST, parse_reply, request_body};
use crate::{OpenAiCompat, Provider, ProviderError};

#[test]
fn reply_is_ordered_by_index_and_validated() {
    let reply = json!({"data": [
        {"index": 1, "embedding": [0.0, 1.0]},
        {"index": 0, "embedding": [1.0, 0.0]},
    ]});
    assert_eq!(
        parse_reply(&reply, 2).unwrap(),
        vec![vec![1.0, 0.0], vec![0.0, 1.0]]
    );
    // Wrong count, mixed dimensions, repeated index, junk: all refused.
    assert!(parse_reply(&reply, 3).is_err());
    let mixed = json!({"data": [{"embedding": [1.0]}, {"embedding": [1.0, 2.0]}]});
    assert!(parse_reply(&mixed, 2).is_err());
    let repeated =
        json!({"data": [{"index": 0, "embedding": [1.0]}, {"index": 0, "embedding": [1.0]}]});
    assert!(parse_reply(&repeated, 2).is_err());
    assert!(parse_reply(&json!({"data": [{"embedding": []}]}), 1).is_err());
    assert!(parse_reply(&json!({"data": [{"embedding": ["x"]}]}), 1).is_err());
    assert!(parse_reply(&json!({"error": "no"}), 1).is_err());
}

#[test]
fn inputs_are_clipped_by_characters() {
    let long = "ж".repeat(MAX_INPUT_CHARS + 50);
    let body = request_body(
        "m",
        &[long, "short".to_string()],
        "https://example.test",
        false,
    );
    let sent = body["input"][0].as_str().unwrap();
    assert_eq!(sent.chars().count(), MAX_INPUT_CHARS);
    assert_eq!(body["input"][1], "short");
    assert_eq!(body["model"], "m");
}

/// What the fake server saw: request line + headers + body per connection.
type Seen = Arc<Mutex<Vec<(String, Value)>>>;

/// Answers each connection with `respond(request_number, inputs)` -> (status line, body).
async fn serve(
    respond: impl Fn(usize, usize) -> (&'static str, String) + Send + 'static,
) -> (u16, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        let mut n = 0;
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head, body) = loop {
                let read = socket.read(&mut chunk).await.unwrap_or(0);
                if read == 0 {
                    break (String::new(), Vec::new());
                }
                buf.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(split) = text.find("\r\n\r\n") {
                    let head = text[..split].to_string();
                    let len = head
                        .to_ascii_lowercase()
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: ").map(str::to_string))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if buf.len() >= split + 4 + len {
                        break (head, buf[split + 4..split + 4 + len].to_vec());
                    }
                }
            };
            let json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let inputs = json["input"].as_array().map_or(0, Vec::len);
            log.lock().unwrap().push((head, json));
            let (status, reply) = respond(n, inputs);
            n += 1;
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
        }
    });
    (port, seen)
}

fn provider(port: u16) -> OpenAiCompat {
    let cfg = ProviderConfig {
        base_url: format!("http://127.0.0.1:{port}/v1"),
        ..Default::default()
    };
    OpenAiCompat::new(
        "emb",
        cfg,
        ProviderDefaults::default(),
        Some("sk-test".to_string()),
        BTreeMap::new(),
    )
    .unwrap()
    .with_backoff_base(std::time::Duration::from_millis(1))
}

fn vectors_reply(inputs: usize) -> String {
    let data: Vec<Value> = (0..inputs)
        .map(|i| json!({"index": i, "embedding": [i as f64 + 1.0, 0.5]}))
        .collect();
    json!({"data": data}).to_string()
}

#[tokio::test]
async fn embed_splits_batches_and_authenticates() {
    let (port, seen) = serve(|_, inputs| ("200 OK", vectors_reply(inputs))).await;
    let n = MAX_INPUTS_PER_REQUEST + 6;
    let inputs: Vec<String> = (0..n).map(|i| format!("text {i}")).collect();
    let out = provider(port)
        .embed("text-embedding-3-small", &inputs)
        .await
        .unwrap();
    assert_eq!(out.len(), n);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "two requests: 64 + 6 inputs");
    let (head, body) = &seen[0];
    assert!(head.starts_with("POST /v1/embeddings "), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer sk-test")
    );
    assert_eq!(body["model"], "text-embedding-3-small");
    assert_eq!(
        body["input"].as_array().unwrap().len(),
        MAX_INPUTS_PER_REQUEST
    );
    // Vectors come back in input order across the batches.
    assert_eq!(out[0][0], 1.0);
    assert_eq!(
        out[MAX_INPUTS_PER_REQUEST][0], 1.0,
        "second batch restarts its own index"
    );
}

#[tokio::test]
async fn embed_retries_a_server_error_then_succeeds() {
    let (port, seen) = serve(|n, inputs| {
        if n == 0 {
            (
                "503 Service Unavailable",
                json!({"error": {"message": "busy"}}).to_string(),
            )
        } else {
            ("200 OK", vectors_reply(inputs))
        }
    })
    .await;
    let out = provider(port).embed("m", &["a".to_string()]).await.unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn measured_batches_keep_accepted_calls_even_when_a_later_vector_is_invalid() {
    let (port, _) = serve(|n, count| match n {
        0 => ("503 Service Unavailable", "{}".into()),
        1 => {
            let mut reply: Value = serde_json::from_str(&vectors_reply(count)).unwrap();
            reply["model"] = json!("served");
            reply["usage"] = json!({
                "prompt_tokens": 500,
                "prompt_tokens_details": {"cached_tokens": 20}
            });
            ("200 OK", reply.to_string())
        }
        _ => (
            "200 OK",
            json!({"data": [], "usage": {"total_tokens": 7}}).to_string(),
        ),
    })
    .await;
    let provider: Arc<dyn Provider> = Arc::new(provider(port));
    let inputs = vec!["note".into(); MAX_INPUTS_PER_REQUEST + 1];
    let (result, calls) = provider
        .embed_measured("requested", &inputs, || Ok(false), std::future::pending())
        .await;
    assert!(matches!(result, Err(ProviderError::Malformed(_))));
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].route.to_string(), "emb/served");
    assert_eq!(calls[0].usage.input_tokens, 500);
    assert_eq!(calls[0].usage.cache_read_tokens, 20);
    assert_eq!(calls[1].route.to_string(), "emb/requested");
    assert_eq!(calls[1].usage.input_tokens, 7);
}

#[tokio::test]
async fn a_revoked_route_cannot_retry_or_send_the_next_batch() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let allowed = Arc::new(AtomicBool::new(true));
    let revoke = allowed.clone();
    let (port, seen) = serve(move |_, _| {
        revoke.store(false, Ordering::SeqCst);
        ("503 Service Unavailable", "{}".into())
    })
    .await;
    let provider: Arc<dyn Provider> = Arc::new(provider(port));
    let inputs = vec!["note".into(); MAX_INPUTS_PER_REQUEST + 1];
    let (result, calls) = provider
        .embed_measured(
            "m",
            &inputs,
            || {
                if allowed.load(Ordering::SeqCst) {
                    Ok(false)
                } else {
                    Err(ProviderError::Config("zdr_blocked".into()))
                }
            },
            std::future::pending(),
        )
        .await;
    assert!(matches!(result, Err(ProviderError::Config(message)) if message == "zdr_blocked"));
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(calls.is_empty());
}

#[tokio::test]
async fn queued_embedding_rechecks_a_revoked_route() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    for zdr in [false, true] {
        let (port, seen) = serve(|_, inputs| ("200 OK", vectors_reply(inputs))).await;
        let transport = provider(port);
        let headers = transport.request_headers(None);
        let governor = crate::governor::governor_for(
            &format!("http://127.0.0.1:{port}/v1/embeddings"),
            transport.api_key.as_deref(),
            &headers,
        );
        let cooldown = governor.start_cooldown(Duration::from_secs(60)).unwrap();
        let allowed = AtomicBool::new(true);
        let provider: Arc<dyn Provider> = Arc::new(transport);
        let inputs = ["private note".into()];
        let request = provider.embed_checked("m", &inputs, || {
            if allowed.load(Ordering::Relaxed) {
                Ok(zdr)
            } else {
                Err(ProviderError::Config("zdr_blocked".into()))
            }
        });
        tokio::pin!(request);
        assert!(futures::poll!(&mut request).is_pending());
        allowed.store(false, Ordering::Relaxed);
        governor.clear_cooldown(cooldown);
        assert!(matches!(request.await,
            Err(ProviderError::Config(message)) if message == "zdr_blocked"));
        assert!(seen.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_request_encoded_without_zdr_cannot_retry_after_policy_tightens() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let strict = Arc::new(AtomicBool::new(false));
    let tighten = strict.clone();
    let (port, seen) = serve(move |_, _| {
        tighten.store(true, Ordering::Relaxed);
        ("503 Service Unavailable", "{}".into())
    })
    .await;
    let provider: Arc<dyn Provider> = Arc::new(provider(port).with_zdr_only(strict.clone()));
    let result = provider
        .embed_checked("m", &["private note".into()], || {
            Ok(strict.load(Ordering::Relaxed))
        })
        .await;
    assert!(matches!(result,
        Err(ProviderError::Config(message)) if message.starts_with("zdr_blocked")));
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn embedding_wire_uses_session_or_registry_zdr_without_leaking_between_requests() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let (port, seen) = serve(|_, inputs| ("200 OK", vectors_reply(inputs))).await;
    let strict = Arc::new(AtomicBool::new(false));
    let transport = OpenAiCompat::new(
        "emb-router",
        ProviderConfig {
            base_url: "http://openrouter.ai/api/v1".into(),
            proxy: Some(format!("http://127.0.0.1:{port}")),
            ..Default::default()
        },
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    )
    .unwrap()
    .with_zdr_only(strict.clone());
    let provider: Arc<dyn Provider> = Arc::new(transport);
    let inputs = ["private note".into()];
    provider
        .embed_checked("m", &inputs, || Ok(true))
        .await
        .unwrap();
    provider.embed("m", &inputs).await.unwrap();
    strict.store(true, Ordering::Relaxed);
    provider.embed("m", &inputs).await.unwrap();
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].1["provider"]["zdr"], true);
    assert!(requests[1].1.get("provider").is_none());
    assert_eq!(requests[2].1["provider"]["zdr"], true);
}

#[tokio::test]
async fn embed_does_not_retry_an_auth_error() {
    let (port, seen) = serve(|_, _| {
        (
            "401 Unauthorized",
            json!({"error": {"message": "bad key"}}).to_string(),
        )
    })
    .await;
    let err = provider(port)
        .embed("m", &["a".to_string()])
        .await
        .unwrap_err();
    assert!(matches!(err, ProviderError::Auth(_)), "{err:?}");
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn embed_rejects_a_reply_with_the_wrong_count() {
    let (port, _) = serve(|_, _| ("200 OK", vectors_reply(1))).await;
    let inputs = vec!["a".to_string(), "b".to_string()];
    let err = provider(port).embed("m", &inputs).await.unwrap_err();
    assert!(matches!(err, ProviderError::Malformed(_)), "{err:?}");
}
