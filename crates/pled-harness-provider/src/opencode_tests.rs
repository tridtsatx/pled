use pled_harness_types::Effort;
use serde_json::json;

use super::*;

fn sample_catalog() -> String {
    json!({
        "opencode": {
            "id": "opencode",
            "api": "https://opencode.ai/zen/v1",
            "npm": "@ai-sdk/openai-compatible",
            "env": ["OPENCODE_API_KEY"],
            "models": {
                "deepseek-v4-flash-free": {
                    "id": "deepseek-v4-flash-free",
                    "name": "DeepSeek V4 Flash Free",
                    "go": {"zdr": true, "limited_regions": true},
                    "reasoning": true,
                    "reasoning_options": [
                        {"type": "effort", "values": ["low", "high", "max"]}
                    ],
                    "tool_call": true,
                    "attachment": false,
                    "modalities": {"input": ["text"], "output": ["text"]},
                    "limit": {"context": 200000, "output": 128000},
                    "cost": {"input": 0, "output": 0, "cache_read": 0}
                },
                "muse-spark-1.3-contributor-free": {
                    "id": "muse-spark-1.3-contributor-free",
                    "name": "Muse Spark 1.3 Free",
                    "reasoning": true,
                    "reasoning_options": [
                        {"type": "effort", "values": ["low", "medium", "high"]}
                    ],
                    "tool_call": true,
                    "attachment": true,
                    "modalities": {"input": ["text", "image"], "output": ["text"]},
                    "limit": {"context": 1048576, "output": 131072},
                    "cost": {"input": 0, "output": 0, "cache_read": 0}
                },
                "claude-sonnet-4-20250514": {
                    "id": "claude-sonnet-4-20250514",
                    "name": "Claude Sonnet 4",
                    "reasoning": true,
                    "reasoning_options": [
                        {"type": "effort", "values": ["low", "medium", "high", "max"]}
                    ],
                    "tool_call": true,
                    "attachment": true,
                    "modalities": {"input": ["text", "image", "pdf"], "output": ["text"]},
                    "limit": {"context": 200000, "output": 64000},
                    "cost": {"input": 3, "output": 15, "cache_read": 0.3}
                },
                "glm-5-free": {
                    "id": "glm-5-free",
                    "name": "GLM-5 Free",
                    "reasoning": true,
                    "reasoning_options": [{"type": "toggle"}],
                    "tool_call": true,
                    "attachment": false,
                    "modalities": {"input": ["text"], "output": ["text"]},
                    "limit": {"context": 204800, "output": 131072},
                    "cost": {"input": 0, "output": 0, "cache_read": 0}
                }
            }
        }
    })
    .to_string()
}

#[test]
fn filters_only_free_models() {
    let catalog = sample_catalog();
    let models = parse_free_models(catalog.as_bytes()).unwrap();
    // 3 free, 1 paid (claude-sonnet-4) should be filtered out
    assert_eq!(models.len(), 3);
    assert!(models.iter().all(|m| m.route.provider == "opencode"));
    assert!(
        models
            .iter()
            .all(|m| m.pricing.as_ref().unwrap().input_per_m == 0.0)
    );
    // Paid model not present
    assert!(
        !models
            .iter()
            .any(|m| m.route.model == "claude-sonnet-4-20250514")
    );
}

#[test]
fn maps_model_fields_correctly() {
    let catalog = sample_catalog();
    let models = parse_free_models(catalog.as_bytes()).unwrap();

    let ds = models
        .iter()
        .find(|m| m.route.model == "deepseek-v4-flash-free")
        .unwrap();
    assert_eq!(ds.display_name, "DeepSeek V4 Flash Free");
    assert_eq!(ds.privacy.zdr, Some(true));
    assert!(ds.privacy.limited_regions);
    assert_eq!(ds.context_window, Some(200_000));
    assert!(ds.supports_reasoning);
    assert!(!ds.supports_vision);
    assert_eq!(
        ds.supported_efforts,
        Some(vec![Effort::Low, Effort::High, Effort::Max])
    );
}

#[test]
fn maps_vision_from_attachment() {
    let catalog = sample_catalog();
    let models = parse_free_models(catalog.as_bytes()).unwrap();

    let muse = models
        .iter()
        .find(|m| m.route.model == "muse-spark-1.3-contributor-free")
        .unwrap();
    assert!(muse.supports_vision);
}

#[test]
fn toggle_only_reasoning_gives_no_efforts() {
    let catalog = sample_catalog();
    let models = parse_free_models(catalog.as_bytes()).unwrap();

    let glm = models
        .iter()
        .find(|m| m.route.model == "glm-5-free")
        .unwrap();
    assert!(glm.supports_reasoning);
    assert_eq!(glm.supported_efforts, None);
}

#[test]
fn missing_opencode_provider_is_error() {
    assert!(parse_free_models(br#"{"other": {}}"#.as_slice()).is_err());
}

#[test]
fn malformed_rows_are_skipped_but_trailing_garbage_invalidates_the_catalog() {
    let catalog = r#"{"opencode":{"models":{
        "bad":false,"missing":{"id":"unknown","cost":{"input":0}},
        "valid":{"id":"valid","cost":{"input":0,"output":0},"name":"Escaped \u2603"}
    }}}"#;
    let models = parse_free_models(catalog.as_bytes()).unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].display_name, "Escaped \u{2603}");
    assert!(parse_free_models(format!("{catalog} garbage").as_bytes()).is_err());
}

#[tokio::test]
async fn catalog_reader_handles_split_tokens_and_propagates_transport_failure() {
    let json = sample_catalog();
    let chunks = json
        .as_bytes()
        .chunks(17)
        .map(|part| Ok::<_, &str>(bytes::Bytes::copy_from_slice(part)));
    let free = read_catalog(futures::stream::iter(chunks)).await.unwrap();
    assert_eq!(free.len(), 3);

    let broken = futures::stream::iter([Ok(bytes::Bytes::from(json)), Err("truncated HTTP body")]);
    assert!(matches!(
        read_catalog(broken).await,
        Err(ProviderError::Transport(_))
    ));
}

#[test]
fn opencode_headers_are_valid() {
    let headers = opencode_headers("test-session-123");
    assert_eq!(headers.len(), 4);

    let ua = headers.iter().find(|(k, _)| k == "User-Agent").unwrap();
    assert!(ua.1.starts_with("opencode/"));

    let client = headers
        .iter()
        .find(|(k, _)| k == "x-opencode-client")
        .unwrap();
    assert_eq!(client.1, "cli");

    let session = headers
        .iter()
        .find(|(k, _)| k == "x-opencode-session")
        .unwrap();
    assert_eq!(session.1, "test-session-123");

    let req_id = headers
        .iter()
        .find(|(k, _)| k == "x-opencode-request")
        .unwrap();
    assert_eq!(req_id.1.len(), 32); // 16 bytes = 32 hex chars
}

#[test]
fn random_hex_id_is_unique() {
    let a = random_hex_id();
    let b = random_hex_id();
    assert_ne!(a, b);
    assert_eq!(a.len(), 32);
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

#[test]
fn opencode_headers_apply_to_opencode_hosts_and_not_others() {
    use crate::Compat;
    use crate::builtin::find_builtin;
    use crate::registry::synthesize_opencode;
    use pled_harness_types::ProviderKind;

    let session_key = "pled-12345678-abcd:main";
    let expected_ua = format!("opencode/{OPENCODE_VERSION}");

    // 1. Builtin opencode-go & opencode-zen.
    for id in ["opencode-go", "opencode-zen"] {
        let cfg = find_builtin(id).expect(id).to_config();
        let provider =
            OpenAiCompat::new(id, cfg, ProviderDefaults::default(), None, BTreeMap::new())
                .expect("provider builds");
        let h1 = provider.request_headers(Some(session_key));
        let h2 = provider.request_headers(Some(session_key));
        assert_eq!(
            header_value(&h1, "User-Agent"),
            Some(expected_ua.as_str()),
            "{id}"
        );
        assert_eq!(header_value(&h1, "x-opencode-client"), Some("cli"), "{id}");
        assert_eq!(
            header_value(&h1, "x-opencode-session"),
            Some(session_key),
            "{id}"
        );
        let r1 = header_value(&h1, "x-opencode-request").expect("request id 1");
        let r2 = header_value(&h2, "x-opencode-request").expect("request id 2");
        assert_eq!(r1.len(), 32);
        assert_ne!(r1, r2, "{id} must generate a fresh x-opencode-request");
    }

    // 2. Synthesized free tier `opencode`: no static headers in config, dynamic on transport.
    let mut synthesized = BTreeMap::new();
    synthesize_opencode(&mut synthesized);
    let free_cfg = synthesized
        .remove("opencode")
        .expect("opencode synthesized");
    assert!(free_cfg.headers.is_empty());
    let free_provider = OpenCodeProvider::new(
        "opencode".to_string(),
        free_cfg,
        ProviderDefaults::default(),
        Some("public".to_string()),
        BTreeMap::new(),
    )
    .expect("free tier provider builds");
    assert!(free_provider.resends_reasoning("deepseek-v4-flash-free"));
    let fh = free_provider.inner.request_headers(Some(session_key));
    assert_eq!(header_value(&fh, "User-Agent"), Some(expected_ua.as_str()));
    assert_eq!(header_value(&fh, "x-opencode-client"), Some("cli"));
    assert_eq!(header_value(&fh, "x-opencode-session"), Some(session_key));
    assert_eq!(
        header_value(&fh, "x-opencode-request")
            .expect("request id")
            .len(),
        32
    );

    // 3. User config pointing at opencode.ai.
    let user_cfg = ProviderConfig {
        kind: ProviderKind::OpenAi,
        base_url: "https://opencode.ai/custom/v1".to_string(),
        ..ProviderConfig::default()
    };
    let user_provider = OpenAiCompat::new(
        "my-opencode",
        user_cfg,
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    )
    .expect("user opencode provider builds");
    let uh = user_provider.request_headers(Some("ses_user:agt_1"));
    assert_eq!(
        header_value(&uh, "x-opencode-session"),
        Some("ses_user:agt_1")
    );

    // 4. Fallback when cache_key is None.
    let fb1 = user_provider.request_headers(None);
    let fb2 = user_provider.request_headers(None);
    let s1 = header_value(&fb1, "x-opencode-session").expect("fallback session");
    let s2 = header_value(&fb2, "x-opencode-session").expect("fallback session");
    assert!(!s1.is_empty());
    assert_eq!(s1, fallback_session_id());
    assert_eq!(s1, s2, "fallback session id is stable per process");
    assert_ne!(
        header_value(&fb1, "x-opencode-request"),
        header_value(&fb2, "x-opencode-request"),
    );

    // 5. Non-opencode providers get no opencode headers.
    for url in [
        "https://api.openai.com/v1",
        "https://openrouter.ai/api/v1",
        "http://localhost:11434/v1",
    ] {
        assert!(!Compat::for_base_url(url).opencode_headers, "{url}");
        let cfg = ProviderConfig {
            base_url: url.to_string(),
            ..ProviderConfig::default()
        };
        let non_opencode = OpenAiCompat::new(
            "other",
            cfg,
            ProviderDefaults::default(),
            None,
            BTreeMap::new(),
        )
        .expect("non-opencode builds");
        let h = non_opencode.request_headers(Some(session_key));
        assert!(h.is_empty(), "{url} unexpectedly got headers: {h:?}");
    }
}

async fn read_http_headers(socket: &mut tokio::net::TcpStream) -> Vec<(String, String)> {
    use tokio::io::AsyncReadExt;

    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        let n = socket.read(&mut buf).await.expect("read");
        assert!(n > 0, "unexpected EOF before headers");
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };
    let text = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let content_length = text
        .lines()
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())
                .flatten()
        })
        .next()
        .unwrap_or(0);
    while raw.len() < head_end + 4 + content_length {
        let n = socket.read(&mut buf).await.expect("read body");
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect()
}

async fn spawn_header_capture_server(
    expected_requests: usize,
) -> (u16, tokio::task::JoinHandle<Vec<Vec<(String, String)>>>) {
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = tokio::spawn(async move {
        let mut captured = Vec::with_capacity(expected_requests);
        let sse_body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        for _ in 0..expected_requests {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let headers = read_http_headers(&mut socket).await;
            captured.push(headers);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{sse_body}"
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
            let _ = socket.shutdown().await;
        }
        captured
    });
    (port, handle)
}

async fn drain_completion(provider: &dyn Provider, cache_key: Option<&str>) {
    use futures::StreamExt;

    let req = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "kimi-k2.7-code".to_string(),
        cache_key: cache_key.map(str::to_string),
        ..Default::default()
    };
    let mut stream = provider.complete(req).await.expect("complete opens");
    while let Some(item) = stream.next().await {
        item.expect("stream item ok");
    }
}

#[tokio::test]
async fn http_wire_sends_opencode_headers_and_skips_non_opencode() {
    use crate::Compat;

    let (port, server) = spawn_header_capture_server(6).await;
    let base_url = format!("http://127.0.0.1:{port}");
    let expected_ua = format!("opencode/{OPENCODE_VERSION}");

    // 1. OpenCodeProvider (free tier): 2 requests with cache_key, 1 with None.
    let free = OpenCodeProvider::new(
        "opencode".to_string(),
        ProviderConfig {
            base_url: base_url.clone(),
            ..ProviderConfig::default()
        },
        ProviderDefaults::default(),
        Some("public".to_string()),
        BTreeMap::new(),
    )
    .expect("free builds");
    drain_completion(&free, Some("ses_free:main")).await;
    drain_completion(&free, Some("ses_free:main")).await;
    drain_completion(&free, None).await;

    // 2. OpenAiCompat with opencode.ai compat (opencode-go / opencode-zen): 2 requests.
    let go = OpenAiCompat::new(
        "opencode-go",
        ProviderConfig {
            base_url: base_url.clone(),
            ..ProviderConfig::default()
        },
        ProviderDefaults::default(),
        Some("sk-opencode".to_string()),
        BTreeMap::new(),
    )
    .expect("go builds")
    .with_compat(Compat::for_base_url("https://opencode.ai/zen/go/v1"));
    drain_completion(&go, Some("ses_go:agt_sub")).await;
    drain_completion(&go, Some("ses_go:agt_sub")).await;

    // 3. Non-opencode OpenAiCompat: 1 request with cache_key.
    let plain = OpenAiCompat::new(
        "plain",
        ProviderConfig {
            base_url,
            ..ProviderConfig::default()
        },
        ProviderDefaults::default(),
        Some("sk-plain".to_string()),
        BTreeMap::new(),
    )
    .expect("plain builds");
    drain_completion(&plain, Some("ses_plain:main")).await;

    let captured = server.await.expect("server task");
    assert_eq!(captured.len(), 6);

    for (idx, expected_session) in [
        (0, "ses_free:main"),
        (1, "ses_free:main"),
        (2, fallback_session_id()),
        (3, "ses_go:agt_sub"),
        (4, "ses_go:agt_sub"),
    ] {
        let h = &captured[idx];
        assert_eq!(
            header_value(h, "user-agent"),
            Some(expected_ua.as_str()),
            "request {idx}"
        );
        assert_eq!(
            header_value(h, "x-opencode-client"),
            Some("cli"),
            "request {idx}"
        );
        assert_eq!(
            header_value(h, "x-opencode-session"),
            Some(expected_session),
            "request {idx}"
        );
        assert_eq!(
            header_value(h, "x-opencode-request")
                .expect("x-opencode-request")
                .len(),
            32
        );
    }

    assert_ne!(
        header_value(&captured[0], "x-opencode-request"),
        header_value(&captured[1], "x-opencode-request"),
        "free tier requests must get distinct x-opencode-request"
    );
    assert_ne!(
        header_value(&captured[3], "x-opencode-request"),
        header_value(&captured[4], "x-opencode-request"),
        "opencode-go requests must get distinct x-opencode-request"
    );

    let plain_headers = &captured[5];
    assert!(
        header_value(plain_headers, "user-agent").is_some_and(|ua| ua.starts_with("pled/")),
        "non-opencode keeps pled User-Agent: {plain_headers:?}"
    );
    assert!(header_value(plain_headers, "x-opencode-client").is_none());
    assert!(header_value(plain_headers, "x-opencode-session").is_none());
    assert!(header_value(plain_headers, "x-opencode-request").is_none());
}
