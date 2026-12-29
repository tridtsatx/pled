use std::collections::BTreeMap;

use base64::Engine;
use pled_harness_types::{
    CallId, ContentBlock, Effort, ImageSource, Message, ModelConfig, ProviderConfig,
    ProviderDefaults, Role, ToolDefinition,
};
use serde_json::json;

use crate::{CompletionRequest, OpenAiCompat, Provider, ProviderError, redact, shared};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn make_provider(
    models: Vec<ModelConfig>,
    reasoning: Option<bool>,
    effort_map: BTreeMap<String, String>,
    extra_body: Option<serde_json::Value>,
) -> OpenAiCompat {
    let cfg = ProviderConfig {
        kind: Default::default(),
        base_url: "https://llm.example.test/v1".to_string(),
        api_key: None,
        api_key_env: None,
        models,
        catalog: true,
        context_window: Some(128_000),
        reasoning,
        effort_map,
        extra_body,
        headers: BTreeMap::new(),
        proxy: None,
        ..Default::default()
    };
    OpenAiCompat::new(
        "openai",
        cfg,
        ProviderDefaults::default(),
        Some("test-key".to_string()),
        BTreeMap::new(),
    )
    .expect("valid provider")
}

#[test]
fn test_build_body_system_merge() {
    let provider = make_provider(vec![], None, BTreeMap::new(), None);

    // 1. Both static and dynamic
    let req1 = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "gpt-4o".to_string(),
        system_static: "Static prompt".to_string(),
        system_dynamic: "Dynamic prompt".to_string(),
        messages: vec![],
        tools: vec![],
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };
    let body1 = provider.build_body(&req1);
    assert_eq!(
        body1["messages"][0]["content"],
        "Static prompt\n\nDynamic prompt"
    );
    assert_eq!(body1["messages"][0]["role"], "system");

    // 2. Static only (dynamic empty -> skipped)
    let req2 = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "gpt-4o".to_string(),
        system_static: "Static prompt".to_string(),
        system_dynamic: String::new(),
        messages: vec![],
        tools: vec![],
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };
    let body2 = provider.build_body(&req2);
    assert_eq!(body2["messages"][0]["content"], "Static prompt");

    // 3. Dynamic only
    let req3 = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "gpt-4o".to_string(),
        system_static: String::new(),
        system_dynamic: "Dynamic prompt".to_string(),
        messages: vec![],
        tools: vec![],
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };
    let body3 = provider.build_body(&req3);
    assert_eq!(body3["messages"][0]["content"], "Dynamic prompt");
}

#[test]
fn test_build_body_messages_conversion() {
    let provider = make_provider(vec![], None, BTreeMap::new(), None);

    let call_id = CallId::new("call_abc123");
    let req = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "gpt-4o".to_string(),
        system_static: "System".to_string(),
        system_dynamic: String::new(),
        messages: shared(vec![
            Message {
                role: Role::User,
                content: vec![
                    ContentBlock::Text {
                        text: "Hello".to_string(),
                    },
                    ContentBlock::Reasoning {
                        text: "Dropped reasoning".to_string(),
                        signature: None,
                    },
                ],
                meta: pled_harness_types::MessageMeta::default(),
            },
            Message {
                role: Role::Assistant,
                content: vec![
                    ContentBlock::Text {
                        text: "Thinking done".to_string(),
                    },
                    ContentBlock::ToolUse {
                        id: call_id.clone(),
                        name: "read_file".to_string(),
                        input: json!({"path": "src/main.rs"}),
                    },
                ],
                meta: pled_harness_types::MessageMeta::default(),
            },
            Message {
                role: Role::Tool,
                content: vec![ContentBlock::ToolResult {
                    call_id: call_id.clone(),
                    content: "file content here".to_string(),
                    is_error: false,
                }],
                meta: pled_harness_types::MessageMeta::default(),
            },
            Message {
                role: Role::Assistant,
                content: vec![ContentBlock::ToolUse {
                    id: CallId::new("call_xyz"),
                    name: "list_dir".to_string(),
                    input: json!({"path": "."}),
                }],
                meta: pled_harness_types::MessageMeta::default(),
            },
        ]),
        tools: vec![],
        effort: None,
        max_output_tokens: Some(4096),
        cache_key: None,
        wait_observer: Default::default(),
    };

    let body = provider.build_body(&req);
    let msgs = body["messages"].as_array().expect("messages array");
    assert_eq!(msgs.len(), 5); // 1 system + 4 req

    // User message
    assert_eq!(msgs[1]["role"], "user");
    assert_eq!(msgs[1]["content"], "Hello");

    // Assistant message with text and tool call
    assert_eq!(msgs[2]["role"], "assistant");
    assert_eq!(msgs[2]["content"], "Thinking done");
    assert_eq!(msgs[2]["tool_calls"][0]["id"], "call_abc123");
    assert_eq!(msgs[2]["tool_calls"][0]["type"], "function");
    assert_eq!(msgs[2]["tool_calls"][0]["function"]["name"], "read_file");
    assert_eq!(
        msgs[2]["tool_calls"][0]["function"]["arguments"],
        json!({"path": "src/main.rs"}).to_string()
    );

    // Tool result message
    assert_eq!(msgs[3]["role"], "tool");
    assert_eq!(msgs[3]["tool_call_id"], "call_abc123");
    assert_eq!(msgs[3]["content"], "file content here");

    // Assistant with tool call only -> content is null
    assert_eq!(msgs[4]["role"], "assistant");
    assert!(msgs[4]["content"].is_null());
    assert_eq!(msgs[4]["tool_calls"][0]["id"], "call_xyz");

    // max_tokens
    assert_eq!(body["max_tokens"], 4096);
}

#[test]
fn test_build_body_tools_shape() {
    let provider = make_provider(vec![], None, BTreeMap::new(), None);

    // With tools
    let req = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "gpt-4o".to_string(),
        system_static: "Sys".to_string(),
        system_dynamic: String::new(),
        messages: vec![],
        tools: vec![ToolDefinition {
            name: "get_weather".to_string(),
            description: "Get current weather".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "location": { "type": "string" }
                },
                "required": ["location"]
            }),
        }],
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };
    let body = provider.build_body(&req);
    assert_eq!(body["tool_choice"], "auto");
    let tools = body["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["type"], "function");
    assert_eq!(tools[0]["function"]["name"], "get_weather");
    assert_eq!(tools[0]["function"]["description"], "Get current weather");
    assert_eq!(
        tools[0]["function"]["parameters"]["required"],
        json!(["location"])
    );

    // Without tools
    let req_no_tools = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        tools: vec![],
        ..req
    };
    let body_no_tools = provider.build_body(&req_no_tools);
    assert!(body_no_tools.get("tools").is_none());
    assert!(body_no_tools.get("tool_choice").is_none());
}

#[test]
fn test_build_body_reasoning_effort_and_map() {
    let mut effort_map = BTreeMap::new();
    effort_map.insert("high".to_string(), "extreme".to_string());
    effort_map.insert("max".to_string(), "maximum".to_string());

    let provider = make_provider(
        vec![ModelConfig {
            id: "custom-reasoning".to_string(),
            display_name: None,
            context_window: None,
            reasoning: Some(true),
            efforts: None,
            ..Default::default()
        }],
        None,
        effort_map,
        None,
    );

    // 1. Model heuristic enables reasoning (e.g. o3-mini)
    let req_o3 = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "o3-mini".to_string(),
        system_static: "".to_string(),
        system_dynamic: "".to_string(),
        messages: vec![],
        tools: vec![],
        effort: Some(Effort::Medium),
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };
    let body_o3 = provider.build_body(&req_o3);
    assert_eq!(body_o3["reasoning_effort"], "medium");

    // 2. High mapped with effort_map override
    let req_high = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        effort: Some(Effort::High),
        ..req_o3.clone()
    };
    let body_high = provider.build_body(&req_high);
    assert_eq!(body_high["reasoning_effort"], "extreme");

    // 3. Max mapped with effort_map override
    let req_max = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        effort: Some(Effort::Max),
        ..req_o3.clone()
    };
    let body_max = provider.build_body(&req_max);
    assert_eq!(body_max["reasoning_effort"], "maximum");

    // 4. Model config reasoning = true
    let req_custom = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "custom-reasoning".to_string(),
        effort: Some(Effort::Low),
        ..req_o3.clone()
    };
    let body_custom = provider.build_body(&req_custom);
    assert_eq!(body_custom["reasoning_effort"], "low");

    // 5. Non-reasoning model (gpt-4o) without heuristic match
    let req_gpt4o = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "gpt-4o".to_string(),
        effort: Some(Effort::High),
        ..req_o3.clone()
    };
    let body_gpt4o = provider.build_body(&req_gpt4o);
    assert!(body_gpt4o.get("reasoning_effort").is_none());
}

#[test]
fn openrouter_zdr_is_enforced_after_body_overrides_and_follows_the_registry_switch() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let strict = Arc::new(AtomicBool::new(true));
    let req = text_req("vendor/m", vec![]);
    for prefs in [
        json!({"zdr": false, "sort": "price"}),
        json!(null),
        json!("bad"),
    ] {
        let mut provider = make_provider(
            vec![],
            None,
            BTreeMap::new(),
            Some(json!({"provider": prefs})),
        )
        .with_zdr_only(Arc::clone(&strict));
        provider.cfg.base_url = "https://openrouter.ai/api/v1".into();
        let body = provider.build_body(&req);
        assert_eq!(body["provider"]["zdr"], true);
        if prefs.is_object() {
            assert_eq!(body["provider"]["sort"], "price");
        }
        strict.store(false, Ordering::Relaxed);
        assert_eq!(provider.build_body(&req)["provider"], prefs);
        strict.store(true, Ordering::Relaxed);
    }
}

#[test]
fn test_build_body_extra_body_merge() {
    let extra = json!({
        "temperature": 0.7,
        "stream_options": {
            "custom_flag": true
        },
        "chat_template_kwargs": {
            "thinking": true
        }
    });

    let provider = make_provider(vec![], None, BTreeMap::new(), Some(extra));

    let req = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "gpt-4o".to_string(),
        system_static: "Static".to_string(),
        system_dynamic: "".to_string(),
        messages: vec![],
        tools: vec![],
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };

    let body = provider.build_body(&req);
    assert_eq!(body["temperature"], 0.7);
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(body["stream_options"]["custom_flag"], true);
    assert_eq!(body["chat_template_kwargs"]["thinking"], true);
}

#[test]
fn test_model_info() {
    let mut pricing = BTreeMap::new();
    pricing.insert(
        "custom-model".to_string(),
        pled_harness_types::Pricing {
            input_per_m: 2.5,
            output_per_m: 10.0,
            cache_read_per_m: Some(1.25),
            cache_write_per_m: None,
            ..pled_harness_types::Pricing::default()
        },
    );

    let cfg = ProviderConfig {
        kind: Default::default(),
        base_url: "https://llm.example.test/v1".to_string(),
        api_key: None,
        api_key_env: None,
        models: vec![ModelConfig {
            id: "custom-model".to_string(),
            display_name: Some("Custom Display".to_string()),
            context_window: Some(64_000),
            reasoning: Some(true),
            efforts: None,
            ..Default::default()
        }],
        catalog: false,
        context_window: Some(128_000),
        reasoning: None,
        effort_map: BTreeMap::new(),
        extra_body: None,
        headers: BTreeMap::new(),
        proxy: None,
        ..Default::default()
    };

    let provider = OpenAiCompat::new("my-openai", cfg, ProviderDefaults::default(), None, pricing)
        .expect("ok");

    // 1. Configured model
    let info = provider.model_info("custom-model");
    assert_eq!(info.route.provider, "my-openai");
    assert_eq!(info.route.model, "custom-model");
    assert_eq!(info.display_name, "Custom Display");
    assert_eq!(info.context_window, Some(64_000));
    assert!(info.supports_reasoning);
    assert_eq!(info.pricing.unwrap().input_per_m, 2.5);

    // 2. Unconfigured model with heuristic reasoning (e.g. deepseek-r1)
    let info2 = provider.model_info("deepseek-r1-distill");
    assert_eq!(info2.display_name, "Deepseek R1 Distill");
    assert_eq!(
        info2.context_window, None,
        "the provider-wide window is the registry's fallback"
    );
    assert!(info2.supports_reasoning);
    assert!(info2.pricing.is_none());

    // 3. Unconfigured model without reasoning (e.g. llama-3.1-8b)
    let info3 = provider.model_info("llama-3.1-8b");
    assert!(!info3.supports_reasoning);
}

/// The provider-wide `context_window` is the registry's fallback below the
/// reference catalog (`ProviderRegistry::context_window`), not a fact about a
/// model: a row and `model_info` keep only a per-model window.
#[tokio::test]
async fn catalog_rows_leave_the_provider_wide_window_out() {
    let cfg = ProviderConfig {
        base_url: "https://llm.example.test/v1".to_string(),
        models: vec![
            ModelConfig {
                id: "pinned".to_string(),
                context_window: Some(64_000),
                ..Default::default()
            },
            ModelConfig {
                id: "bare".to_string(),
                ..Default::default()
            },
        ],
        catalog: false,
        context_window: Some(131_072),
        ..Default::default()
    };
    let provider = OpenAiCompat::new(
        "gateway",
        cfg,
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    )
    .expect("ok");
    let models = provider.list_models().await.expect("ok");
    let window = |id: &str| {
        models
            .iter()
            .find(|m| m.route.model == id)
            .and_then(|m| m.context_window)
    };
    assert_eq!(window("pinned"), Some(64_000));
    assert_eq!(window("bare"), None);
    assert_eq!(provider.model_info("bare").context_window, None);
}

#[tokio::test]
async fn test_list_models_catalog_false() {
    let cfg = ProviderConfig {
        kind: Default::default(),
        base_url: "https://llm.example.test/v1".to_string(),
        api_key: None,
        api_key_env: None,
        models: vec![
            ModelConfig {
                id: "gpt-4o".to_string(),
                display_name: None,
                context_window: None,
                reasoning: None,
                efforts: None,
                ..Default::default()
            },
            ModelConfig {
                id: "o3-mini".to_string(),
                display_name: None,
                context_window: None,
                reasoning: None,
                efforts: None,
                ..Default::default()
            },
        ],
        catalog: false,
        context_window: None,
        reasoning: None,
        effort_map: BTreeMap::new(),
        extra_body: None,
        headers: BTreeMap::new(),
        proxy: None,
        ..Default::default()
    };

    let provider = OpenAiCompat::new(
        "openai",
        cfg,
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    )
    .expect("ok");

    let models = provider.list_models().await.expect("ok");
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].route.model, "gpt-4o");
    assert_eq!(models[1].route.model, "o3-mini");
}

#[tokio::test]
async fn test_list_models_catalog_fetch_and_merge() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await.unwrap();
        let body = json!({
            "data": [
                { "id": "gpt-4o", "go": {"zdr": false, "training": true},
                  "pricing": {"prompt": "0.0000025", "completion": "0.00001"} },
                { "id": "gpt-4o-mini" },
                { "id": "text-embedding-3-small" }
            ]
        })
        .to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let cfg = ProviderConfig {
        kind: Default::default(),
        base_url: format!("http://127.0.0.1:{port}"),
        api_key: None,
        api_key_env: None,
        models: vec![ModelConfig {
            id: "gpt-4o".to_string(),
            display_name: Some("GPT-4o Configured".to_string()),
            context_window: Some(128_000),
            reasoning: Some(false),
            efforts: None,
            ..Default::default()
        }],
        catalog: true,
        context_window: None,
        reasoning: None,
        effort_map: BTreeMap::new(),
        extra_body: None,
        headers: BTreeMap::new(),
        proxy: None,
        ..Default::default()
    };

    let provider = OpenAiCompat::new(
        "test-prov",
        cfg,
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    )
    .expect("ok");

    let models = provider.list_models().await.expect("ok");
    server.await.unwrap();

    assert_eq!(models.len(), 3);
    assert_eq!(models[0].route.model, "gpt-4o");
    assert_eq!(models[0].display_name, "GPT-4o Configured");
    assert_eq!(models[0].pricing.map(|p| p.input_per_m), Some(2.5));
    assert_eq!(models[0].privacy.zdr, Some(false));
    assert!(models[0].privacy.trains_on_data);
    assert_eq!(models[1].route.model, "gpt-4o-mini");
    assert_eq!(models[2].route.model, "text-embedding-3-small");

    // Second call tests cache (server already closed)
    let cached = provider.list_models().await.expect("cached ok");
    assert_eq!(cached.len(), 3);
}

#[test]
fn test_redact_bearer_token() {
    assert_eq!(redact("Bearer sk-test12345"), "Bearer [REDACTED]");
    assert_eq!(redact("bearer abcdef"), "bearer [REDACTED]");
    assert_eq!(redact("BEARER XYZ"), "BEARER [REDACTED]");
    assert_eq!(redact("Bearer: my-token"), "Bearer: [REDACTED]");
    assert_eq!(redact("\"Bearer sk-12345\""), "\"Bearer [REDACTED]\"");
    assert_eq!(
        redact("Bearer token1 and Bearer token2"),
        "Bearer [REDACTED] and Bearer [REDACTED]"
    );
}

#[test]
fn test_redact_api_key() {
    assert_eq!(redact("api_key=mysecret"), "api_key=[REDACTED]");
    assert_eq!(
        redact("api_key=mysecret&model=gpt-4"),
        "api_key=[REDACTED]&model=gpt-4"
    );
    assert_eq!(
        redact("{\"api_key\": \"mysecret\"}"),
        "{\"api_key\": \"[REDACTED]\"}"
    );
    assert_eq!(
        redact("{\"api_key\":\"mysecret\"}"),
        "{\"api_key\":\"[REDACTED]\"}"
    );
    assert_eq!(redact("api_key: mysecret"), "api_key: [REDACTED]");
    assert_eq!(redact("apikey=mysecret"), "apikey=[REDACTED]");
    assert_eq!(redact("api-key: mysecret"), "api-key: [REDACTED]");
}

#[test]
fn test_redact_authorization() {
    assert_eq!(
        redact("Authorization: Bearer secret123"),
        "Authorization: Bearer [REDACTED]"
    );
    assert_eq!(
        redact("{\"authorization\": \"Bearer secret123\"}"),
        "{\"authorization\": \"Bearer [REDACTED]\"}"
    );
    assert_eq!(
        redact("Authorization: secret123"),
        "Authorization: [REDACTED]"
    );
    assert_eq!(
        redact("authorization=secret123"),
        "authorization=[REDACTED]"
    );
}

#[test]
fn test_redact_no_sensitive_data() {
    let safe = "POST https://api.openai.com/v1/chat/completions model=gpt-4o keys=[\"messages\", \"model\"]";
    assert_eq!(redact(safe), safe);
}

#[tokio::test]
async fn test_complete_non_2xx_extracts_error_message() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await.unwrap();
        let error_body = json!({
            "error": {
                "code": "invalid_request_error",
                "message": "Invalid model specified: foo"
            }
        })
        .to_string();
        let resp = format!(
            "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            error_body.len(),
            error_body
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let cfg = ProviderConfig {
        kind: Default::default(),
        base_url: format!("http://127.0.0.1:{port}"),
        api_key: Some("test-key".to_string()),
        api_key_env: None,
        models: vec![],
        catalog: false,
        context_window: None,
        reasoning: None,
        effort_map: BTreeMap::new(),
        extra_body: None,
        headers: BTreeMap::new(),
        proxy: None,
        ..Default::default()
    };

    let provider = OpenAiCompat::new(
        "test-prov",
        cfg,
        ProviderDefaults::default(),
        Some("test-key".to_string()),
        BTreeMap::new(),
    )
    .expect("ok");

    let req = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "invalid-model".to_string(),
        system_static: "".to_string(),
        system_dynamic: "".to_string(),
        messages: vec![],
        tools: vec![],
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };

    let result = provider.complete(req).await;
    server.await.unwrap();

    // The surfaced message is the extracted human-readable text, not raw JSON.
    let expected_message = "invalid_request_error: Invalid model specified: foo";
    match result {
        Err(ProviderError::Http { status, message }) => {
            assert_eq!(status, 400);
            assert_eq!(message, expected_message);
        }
        Err(other) => panic!("expected ProviderError::Http, got: {other}"),
        Ok(_) => panic!("expected ProviderError::Http, got a successful stream"),
    }

    let err: ProviderError = ProviderError::Http {
        status: 400,
        message: expected_message.to_string(),
    };
    let err_str = format!("{err}");
    assert_eq!(
        err_str,
        "request failed (400): invalid_request_error: Invalid model specified: foo"
    );
}

#[tokio::test]
async fn test_provider_with_proxy_routes_through_proxy_rather_than_base_url() {
    let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();

    let proxy_handle = tokio::spawn(async move {
        let (mut socket, _) = proxy_listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let n = socket.read(&mut buf).await.unwrap();
        let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
        let body = json!({ "data": [] }).to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
        req_str
    });

    let unreachable_base = "http://unreachable.test.invalid:9999/v1";
    let cfg = ProviderConfig {
        base_url: unreachable_base.to_string(),
        proxy: Some(format!("http://{proxy_addr}")),
        catalog: true,
        ..Default::default()
    };
    let defaults = ProviderDefaults::default();
    let provider = OpenAiCompat::new(
        "test-provider",
        cfg,
        defaults,
        Some("test-key".to_string()),
        BTreeMap::new(),
    )
    .expect("provider with proxy should build");

    let models = provider
        .refresh_models()
        .await
        .expect("fetch models via proxy");
    assert!(models.is_empty());

    let received = proxy_handle.await.unwrap();
    assert!(
        received.starts_with("GET http://unreachable.test.invalid:9999/v1/models HTTP/1.1"),
        "expected absolute URI request routed to proxy, got: {received}"
    );
}

#[test]
fn test_provider_malformed_proxy_names_provider_and_offending_value() {
    let cfg = ProviderConfig {
        base_url: "https://llm.example.test/v1".to_string(),
        proxy: Some("invalid-proxy-scheme://host:1234".to_string()),
        ..Default::default()
    };
    let res = OpenAiCompat::new(
        "broken-prov",
        cfg,
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    );
    assert!(res.is_err());
    let err = res.err().unwrap();
    let err_msg = format!("{err}");
    assert!(
        err_msg.contains("broken-prov"),
        "error must name provider: {err_msg}"
    );
    assert!(
        err_msg.contains("invalid-proxy-scheme://host:1234"),
        "error must name offending value: {err_msg}"
    );
}

fn user_msg(content: Vec<ContentBlock>) -> Message {
    Message {
        role: Role::User,
        content,
        meta: pled_harness_types::MessageMeta::default(),
    }
}

fn text_req(model: &str, messages: Vec<Message>) -> CompletionRequest {
    CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: model.to_string(),
        system_static: "Sys".to_string(),
        system_dynamic: String::new(),
        messages: shared(messages),
        tools: vec![],
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    }
}

#[test]
fn test_build_body_user_image_parts_vision_model() {
    let provider = make_provider(vec![], None, BTreeMap::new(), None);
    let dir = tempfile::tempdir().expect("tmp");
    let img_path = dir.path().join("pic.png");
    std::fs::write(&img_path, b"\x89PNG fake").expect("write");

    let req = text_req(
        "gpt-4o",
        vec![user_msg(vec![
            ContentBlock::Text {
                text: "look at these".to_string(),
            },
            ContentBlock::Image {
                source: ImageSource::Path(img_path.clone()),
            },
            ContentBlock::Image {
                source: ImageSource::Bytes {
                    mime: "image/webp".to_string(),
                    data: vec![1, 2, 3],
                },
            },
        ])],
    );
    let body = provider.build_body(&req);
    let content = body["messages"][1]["content"]
        .as_array()
        .expect("vision user msg -> content parts array");
    assert_eq!(content[0], json!({"type": "text", "text": "look at these"}));
    assert_eq!(content[1]["type"], "image_url");
    let url1 = content[1]["image_url"]["url"].as_str().expect("url");
    assert!(
        url1.starts_with("data:image/png;base64,"),
        "png data url: {url1}"
    );
    let expect_b64 = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG fake");
    assert_eq!(url1, format!("data:image/png;base64,{expect_b64}"));
    assert_eq!(content[2]["type"], "image_url");
    let url2 = content[2]["image_url"]["url"].as_str().expect("url");
    let expect_b64_2 = base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3]);
    assert_eq!(url2, format!("data:image/webp;base64,{expect_b64_2}"));
}

#[test]
fn test_build_body_user_image_degrades_without_vision() {
    let provider = make_provider(vec![], None, BTreeMap::new(), None);
    let req = text_req(
        "llama-3.1-8b",
        vec![user_msg(vec![
            ContentBlock::Text {
                text: "see".to_string(),
            },
            ContentBlock::Image {
                source: ImageSource::Bytes {
                    mime: "image/png".to_string(),
                    data: vec![7, 8, 9],
                },
            },
        ])],
    );
    let body = provider.build_body(&req);
    let content = &body["messages"][1]["content"];
    assert!(
        content.is_string(),
        "non-vision model keeps string content: {content}"
    );
    assert_eq!(
        content.as_str().expect("string"),
        "see\n[image: image/png, 3 bytes]"
    );
}

#[test]
fn test_build_body_user_image_unreadable_degrades_to_text_part() {
    let provider = make_provider(vec![], None, BTreeMap::new(), None);
    let missing = std::path::PathBuf::from("/nonexistent-dir-xyz/pic.png");
    let req = text_req(
        "gpt-4o",
        vec![user_msg(vec![ContentBlock::Image {
            source: ImageSource::Path(missing.clone()),
        }])],
    );
    let body = provider.build_body(&req);
    let content = body["messages"][1]["content"]
        .as_array()
        .expect("content parts");
    assert_eq!(
        content.len(),
        1,
        "unreadable image folds into the text part"
    );
    let text = content[0]["text"].as_str().expect("text");
    assert_eq!(
        text,
        format!("[image file: {}]", missing.display()),
        "placeholder emitted"
    );
}

#[test]
fn test_build_body_assistant_image_degrades() {
    let provider = make_provider(vec![], None, BTreeMap::new(), None);
    let req = text_req(
        "gpt-4o",
        vec![Message {
            role: Role::Assistant,
            content: vec![
                ContentBlock::Text {
                    text: "done".to_string(),
                },
                ContentBlock::Image {
                    source: ImageSource::Bytes {
                        mime: "image/png".to_string(),
                        data: vec![0],
                    },
                },
            ],
            meta: pled_harness_types::MessageMeta::default(),
        }],
    );
    let body = provider.build_body(&req);
    assert_eq!(
        body["messages"][1]["content"],
        "done\n[image: image/png, 1 bytes]"
    );
}

#[test]
fn test_model_info_vision_and_efforts() {
    let cfg = ProviderConfig {
        kind: Default::default(),
        base_url: "https://api.openai.com/v1".to_string(),
        api_key: None,
        api_key_env: None,
        models: vec![ModelConfig {
            id: "cfg-vl".to_string(),
            display_name: None,
            context_window: None,
            reasoning: None,
            efforts: Some(vec![Effort::Low, Effort::High]),
            ..Default::default()
        }],
        catalog: false,
        context_window: Some(128_000),
        reasoning: None,
        effort_map: BTreeMap::new(),
        extra_body: None,
        headers: BTreeMap::new(),
        proxy: None,
        ..Default::default()
    };
    let provider = OpenAiCompat::new(
        "openai",
        cfg,
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    )
    .expect("ok");

    assert!(provider.model_info("gpt-4o").supports_vision);
    assert!(provider.model_info("meta-llama-4-scout").supports_vision);
    assert!(!provider.model_info("llama-3.1-8b").supports_vision);
    assert!(
        !provider.model_info("o1-mini").supports_vision,
        "excluded keyword wins"
    );

    let cfgd = provider.model_info("cfg-vl");
    assert_eq!(
        cfgd.supported_efforts,
        Some(vec![Effort::Low, Effort::High]),
        "config efforts land on ModelInfo"
    );
    assert_eq!(provider.model_info("gpt-4o").supported_efforts, None);
}

#[tokio::test]
async fn test_builtin_static_models_are_fallback_only_and_never_merged() {
    // 1. Live fetch fails -> static builtin fallback models are returned.
    let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);

    let mut offline_cfg = crate::find_builtin("moonshot")
        .expect("moonshot")
        .to_config();
    offline_cfg.base_url = format!("http://127.0.0.1:{closed_port}");
    let offline_provider = OpenAiCompat::new(
        "moonshot",
        offline_cfg,
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    )
    .expect("ok");

    let fallback = offline_provider
        .list_models()
        .await
        .expect("falls back to static builtin models when /models fails");
    let fallback_ids: Vec<&str> = fallback.iter().map(|m| m.route.model.as_str()).collect();
    assert_eq!(fallback_ids, vec!["kimi-k2.7-code", "kimi-k3"]);

    // 2. Live fetch succeeds -> static builtin models are NEVER merged in.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await.unwrap();
        let body = json!({
            "data": [
                { "id": "kimi-k2.5" }
            ]
        })
        .to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let mut online_cfg = crate::find_builtin("moonshot")
        .expect("moonshot")
        .to_config();
    online_cfg.base_url = format!("http://127.0.0.1:{port}");
    let online_provider = OpenAiCompat::new(
        "moonshot",
        online_cfg,
        ProviderDefaults::default(),
        None,
        BTreeMap::new(),
    )
    .expect("ok");

    let live = online_provider
        .list_models()
        .await
        .expect("live catalog succeeds");
    server.await.unwrap();
    let live_ids: Vec<&str> = live.iter().map(|m| m.route.model.as_str()).collect();
    assert_eq!(live_ids, vec!["kimi-k2.5"]);
}

/// The picker marks a model as taking images from the models.dev reference; the request
/// body must agree, or the image the user attached reaches the model as a placeholder.
#[tokio::test]
async fn build_body_sends_images_when_only_the_reference_knows_vision() {
    let dir = tempfile::tempdir().expect("tmp");
    let path = dir.path().join("reference.json.zst");
    std::fs::write(
        &path,
        r#"{"alibaba":{"models":{"qwen3.7-plus":{"name":"Qwen3.7 Plus",
            "modalities":{"input":["text","image"],"output":["text"]}}}}}"#,
    )
    .expect("write");
    let reference = std::sync::Arc::new(crate::reference::ReferenceCatalog::default());
    reference
        .enable(
            "http://127.0.0.1:9/never",
            path,
            std::time::Duration::from_secs(86_400),
            None,
        )
        .expect("enable");
    reference.ensure().await;

    let req = text_req(
        "qwen3.7-plus",
        vec![user_msg(vec![ContentBlock::Image {
            source: ImageSource::Bytes {
                mime: "image/png".to_string(),
                data: vec![1, 2, 3],
            },
        }])],
    );
    let plain = make_provider(vec![], None, BTreeMap::new(), None);
    assert!(
        plain.build_body(&req)["messages"][1]["content"].is_string(),
        "without the reference the id heuristic says text only"
    );
    let provider = make_provider(vec![], None, BTreeMap::new(), None).with_reference(reference);
    assert!(provider.model_info("qwen3.7-plus").supports_vision);
    let content = provider.build_body(&req)["messages"][1]["content"].clone();
    assert_eq!(content[1]["type"], "image_url", "{content}");
}

#[test]
fn openrouter_live_effort_updates_emit_system_configuration_update() {
    let provider = OpenAiCompat::new(
        "openrouter",
        ProviderConfig {
            base_url: "https://openrouter.ai/api/v1".to_string(),
            ..ProviderConfig::default()
        },
        ProviderDefaults::default(),
        Some("or-key".to_string()),
        BTreeMap::new(),
    )
    .expect("openrouter");
    assert!(provider.supports_effort_updates("anthropic/claude-opus-5.5"));
    assert!(provider.supports_effort_updates("openai/gpt-6-sol"));
    assert!(!provider.supports_effort_updates("openai/gpt-5.6-luna"));
    assert!(!provider.supports_effort_updates("deepseek/deepseek-v4-pro"));

    let mut u2 = Message::user("now think harder");
    u2.meta.effort_before = Some(pled_harness_types::EffortUpdate {
        from: Effort::Low,
        to: Effort::High,
    });
    let req = CompletionRequest {
        model: "openai/gpt-6-sol".to_string(),
        messages: shared(vec![
            Message::user("hi"),
            Message::assistant_text("hello"),
            u2,
        ]),
        effort: Some(Effort::High),
        ..CompletionRequest::default()
    };
    let body = provider.build_body(&req);
    assert_eq!(body["reasoning"]["effort"], "low");
    assert_eq!(body["messages"][3]["role"], "system");
    assert_eq!(body["messages"][3]["content"], "");
    assert_eq!(
        body["messages"][3]["configuration_update"]["reasoning"]["effort"],
        "high"
    );
    assert_eq!(body["messages"][4]["role"], "user");

    // Unsupported model on OpenRouter ignores effort_before completely.
    let unsupported_req = CompletionRequest {
        model: "deepseek/deepseek-v4-pro".to_string(),
        ..req
    };
    let body2 = provider.build_body(&unsupported_req);
    assert!(
        !body2["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .any(|m| m.get("configuration_update").is_some())
    );
}
