use pled_harness_types::{StopReason, StreamEvent, Usage};
use serde_json::json;

use crate::sse::{ChunkState, ResponseReadBudget, SseParser, chunk_to_events};
use crate::sse_typed::usage_event;
use crate::stream_error::retry_after_from_error;

#[test]
fn test_sse_parser_crlf_and_single_line() {
    let mut parser = SseParser::new();
    let data = b"data: hello world\r\n\r\n";
    let events = parser.feed(data);
    assert_eq!(events, vec!["hello world".to_string()]);
}

#[test]
fn test_sse_parser_split_across_chunk_boundaries() {
    let mut parser = SseParser::new();

    // Chunk 1: partial line
    let ev1 = parser.feed(b"dat");
    assert!(ev1.is_empty());

    // Chunk 2: rest of field and partial payload
    let ev2 = parser.feed(b"a: hel");
    assert!(ev2.is_empty());

    // Chunk 3: rest of payload and partial delimiter
    let ev3 = parser.feed(b"lo\n");
    assert!(ev3.is_empty());

    // Chunk 4: final newline completing the delimiter
    let ev4 = parser.feed(b"\n");
    assert_eq!(ev4, vec!["hello".to_string()]);

    // Chunk 5: CRLF split across chunks
    let ev5 = parser.feed(b"data: world\r\n\r");
    assert!(ev5.is_empty());

    let ev6 = parser.feed(b"\n");
    assert_eq!(ev6, vec!["world".to_string()]);
}

#[test]
fn test_sse_parser_comments_and_ignored_fields() {
    let mut parser = SseParser::new();
    let payload = b": this is a comment\r\nevent: message\r\nid: 12345\r\nretry: 3000\r\ndata: actual data\r\n\r\n";
    let events = parser.feed(payload);
    assert_eq!(events, vec!["actual data".to_string()]);
}

#[test]
fn test_sse_parser_multi_line_data() {
    let mut parser = SseParser::new();
    let payload = b"data: first line\ndata: second line\ndata: third line\n\n";
    let events = parser.feed(payload);
    assert_eq!(
        events,
        vec!["first line\nsecond line\nthird line".to_string()]
    );
}

#[test]
fn test_chunk_to_events_openai_tool_calls_across_chunks() {
    let mut state = ChunkState::default();

    // Chunk 1: Tool call start with name, empty arguments
    let chunk1 = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "index": 0,
                    "id": "call_123",
                    "type": "function",
                    "function": {
                        "name": "edit_file",
                        "arguments": ""
                    }
                }]
            }
        }]
    });
    let ev1 = chunk_to_events(&chunk1, &mut state).expect("ok");
    assert_eq!(ev1.len(), 1);
    match &ev1[0] {
        StreamEvent::ToolCallStart { index, id, name } => {
            assert_eq!(*index, 0);
            assert_eq!(id.as_str(), "call_123");
            assert_eq!(name, "edit_file");
        }
        other => panic!("expected ToolCallStart, got {other:?}"),
    }

    // Chunk 2: First arguments delta
    let chunk2 = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "tool_calls": [{
                    "index": 0,
                    "function": {
                        "arguments": "{\"path\": \""
                    }
                }]
            }
        }]
    });
    let ev2 = chunk_to_events(&chunk2, &mut state).expect("ok");
    assert_eq!(ev2.len(), 1);
    match &ev2[0] {
        StreamEvent::ToolCallArgsDelta { index, delta } => {
            assert_eq!(*index, 0);
            assert_eq!(delta, "{\"path\": \"");
        }
        other => panic!("expected ToolCallArgsDelta, got {other:?}"),
    }

    // Chunk 3: Second arguments delta + finish_reason
    let chunk3 = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "tool_calls": [{
                    "index": 0,
                    "function": {
                        "arguments": "src/lib.rs\"}"
                    }
                }]
            },
            "finish_reason": "tool_calls"
        }]
    });
    let ev3 = chunk_to_events(&chunk3, &mut state).expect("ok");
    assert_eq!(ev3.len(), 2);
    match &ev3[0] {
        StreamEvent::ToolCallArgsDelta { index, delta } => {
            assert_eq!(*index, 0);
            assert_eq!(delta, "src/lib.rs\"}");
        }
        other => panic!("expected ToolCallArgsDelta, got {other:?}"),
    }
    match &ev3[1] {
        StreamEvent::MessageEnd { stop } => {
            assert_eq!(*stop, StopReason::ToolUse);
        }
        other => panic!("expected MessageEnd, got {other:?}"),
    }
    assert!(state.any_tool_call());
    assert!(state.message_end_emitted());
}

#[test]
fn test_chunk_to_events_deepseek_reasoning_content() {
    let mut state = ChunkState::default();

    let chunk = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "role": "assistant",
                "reasoning_content": "DeepSeek is analyzing the code..."
            }
        }]
    });

    let events = chunk_to_events(&chunk, &mut state).expect("ok");
    assert_eq!(events.len(), 1);
    match &events[0] {
        StreamEvent::ReasoningDelta { text } => {
            assert_eq!(text, "DeepSeek is analyzing the code...");
        }
        other => panic!("expected ReasoningDelta, got {other:?}"),
    }
}

#[test]
fn test_chunk_to_events_gemini_openai_compat() {
    let mut state = ChunkState::default();

    // Gemini OpenAI compat: reasoning in "reasoning", tool_calls without explicit index
    let chunk = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "reasoning": "Gemini thoughts here",
                "tool_calls": [{
                    "id": "gemini_call_1",
                    "function": {
                        "name": "search_code",
                        "arguments": "{\"query\": \"fn main\"}"
                    }
                }]
            }
        }]
    });

    let events = chunk_to_events(&chunk, &mut state).expect("ok");
    assert_eq!(events.len(), 3);
    match &events[0] {
        StreamEvent::ReasoningDelta { text } => {
            assert_eq!(text, "Gemini thoughts here");
        }
        other => panic!("expected ReasoningDelta, got {other:?}"),
    }
    match &events[1] {
        StreamEvent::ToolCallStart { index, id, name } => {
            assert_eq!(*index, 0);
            assert_eq!(id.as_str(), "gemini_call_1");
            assert_eq!(name, "search_code");
        }
        other => panic!("expected ToolCallStart, got {other:?}"),
    }
    match &events[2] {
        StreamEvent::ToolCallArgsDelta { index, delta } => {
            assert_eq!(*index, 0);
            assert_eq!(delta, "{\"query\": \"fn main\"}");
        }
        other => panic!("expected ToolCallArgsDelta, got {other:?}"),
    }
}

#[test]
fn test_chunk_to_events_usage_with_cached_tokens() {
    let mut state = ChunkState::default();

    let chunk = json!({
        "choices": [],
        "usage": {
            "prompt_tokens": 150,
            "completion_tokens": 42,
            "completion_tokens_details": {
                "reasoning_tokens": 18
            },
            "prompt_tokens_details": {
                "cached_tokens": 80
            }
        }
    });

    let events = chunk_to_events(&chunk, &mut state).expect("ok");
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0],
        StreamEvent::Usage(Usage {
            input_tokens: 150,
            output_tokens: 42,
            reasoning_tokens: 18,
            cache_read_tokens: 80,
            cache_write_tokens: 0,
        })
    );
}

#[test]
fn test_chunk_to_events_finish_reason_mapping() {
    let test_cases = vec![
        ("stop", StopReason::EndTurn),
        ("tool_calls", StopReason::ToolUse),
        ("length", StopReason::MaxTokens),
        ("content_filter", StopReason::ContentFilter),
        (
            "custom_reason",
            StopReason::Other("custom_reason".to_string()),
        ),
    ];

    for (reason, expected_stop) in test_cases {
        let mut state = ChunkState::default();
        let chunk = json!({
            "choices": [{
                "index": 0,
                "delta": {},
                "finish_reason": reason
            }]
        });

        let events = chunk_to_events(&chunk, &mut state).expect("ok");
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0],
            StreamEvent::MessageEnd {
                stop: expected_stop
            }
        );
        assert!(state.message_end_emitted());
    }
}

#[test]
fn test_chunk_to_events_error_payload() {
    let mut state = ChunkState::default();
    let chunk = json!({
        "error": {
            "message": "Quota exceeded",
            "type": "insufficient_quota"
        }
    });

    let err = chunk_to_events(&chunk, &mut state).expect_err("should fail");
    assert!(
        matches!(err, crate::ProviderError::UsageLimit { message, .. } if message == "Quota exceeded")
    );
}

#[test]
fn stream_codes_take_precedence_over_message_hints() {
    use crate::ProviderError;

    let parse =
        |error| chunk_to_events(&json!({"error": error}), &mut ChunkState::new()).unwrap_err();
    for error in [
        json!({"code":"slow_down","message":"busy"}),
        json!({"type":"overloaded_error","message":"busy"}),
        json!({"code":"rate_limit_exceeded","message":"busy"}),
        json!({"message":"Our servers are currently overloaded. Please try again later."}),
    ] {
        assert!(matches!(parse(error), ProviderError::RateLimited(_)));
    }
    for error in [
        json!({"code":"server_error","message":"unauthorized"}),
        json!({"type":"internal_server_error"}),
        json!({"code":"service_unavailable"}),
        json!({"code":"502"}),
    ] {
        assert!(matches!(
            parse(error),
            ProviderError::Http {
                status: 500..=599,
                ..
            }
        ));
    }
    for error in [
        json!({"code":"content_filter","type":"invalid_request_error","message":"rate limit"}),
        json!({"code":403,"type":"cyber_policy","message":"blocked"}),
        json!({"message":"This content was flagged for possible cybersecurity risk."}),
    ] {
        assert!(matches!(parse(error), ProviderError::ContentPolicy(_)));
    }
    let invalid = parse(json!({"code":"invalid_prompt","message":"currently overloaded"}));
    assert!(!invalid.is_retryable());
    assert!(matches!(invalid, ProviderError::Http { status: 400, .. }));
    assert!(matches!(parse(json!({})), ProviderError::Malformed(_)));
}

#[test]
fn context_overflow_inside_a_generic_invalid_request() {
    let mut state = ChunkState::default();
    for error in [
        json!({"code":"context_length_exceeded","type":"invalid_request_error","message":"shorten the input"}),
        json!({"type":"invalid_request_error","message":"prompt is too long: 54000 tokens > 32000 maximum"}),
        json!({"code":400,"status":"INVALID_ARGUMENT","message":"The input token count (32001) exceeds the maximum number of tokens allowed (32000)."}),
    ] {
        let err = chunk_to_events(&json!({"error":error}), &mut state).unwrap_err();
        assert!(
            matches!(err, crate::ProviderError::ContextLength(_)),
            "{err:?}"
        );
    }
}

#[test]
fn test_chunk_to_events_gateway_rate_limit_is_retryable() {
    let mut state = ChunkState::default();
    let chunk = json!({
        "error": {
            "message": "Provider returned error",
            "code": 429,
            "metadata": {
                "raw": "deepseek/deepseek-v4.1-flash is temporarily rate-limited upstream. Please retry shortly.",
                "provider_name": "Novita"
            }
        },
        "user_id": "user_123"
    });

    let err = chunk_to_events(&chunk, &mut state).expect_err("should fail");
    match err {
        crate::ProviderError::RateLimited(msg) => {
            assert!(msg.starts_with("Provider returned error: "), "got {msg}");
            assert!(
                msg.contains("temporarily rate-limited upstream"),
                "got {msg}"
            );
        }
        other => panic!("expected RateLimited error, got {other:?}"),
    }
    assert!(
        chunk_to_events(
            &json!({"error": {"message": "x", "code": 429}}),
            &mut ChunkState::default()
        )
        .expect_err("should fail")
        .is_retryable()
    );
}

#[test]
fn test_chunk_to_events_spent_quota_429_is_terminal() {
    let err = chunk_to_events(
        &json!({"error": {"message": "quota exhausted", "code": 429, "type": "insufficient_quota"}}),
        &mut ChunkState::default(),
    )
    .expect_err("should fail");
    assert!(
        matches!(&err, crate::ProviderError::UsageLimit { message, resets_at: None } if message == "quota exhausted"),
        "{err:?}"
    );
    assert!(!err.is_retryable());
}

#[test]
fn test_chunk_to_events_gateway_400_maps_to_http() {
    let mut state = ChunkState::default();
    let chunk = json!({
        "error": {
            "message": "Provider returned error",
            "code": 400,
            "metadata": {
                "raw": "{\"message\":\"invalid request error trace_id: abc\",\"type\":\"invalid_request_error\"}\n",
                "provider_name": "Novita"
            }
        }
    });

    match chunk_to_events(&chunk, &mut state).expect_err("should fail") {
        crate::ProviderError::Http { status, message } => {
            assert_eq!(status, 400);
            assert!(message.contains("invalid request error trace_id: abc"));
            // raw is trimmed of surrounding whitespace
            assert!(!message.ends_with('\n'));
        }
        other => panic!("expected Http error, got {other:?}"),
    }
}

#[test]
fn test_chunk_to_events_gateway_403_maps_to_auth() {
    let mut state = ChunkState::default();
    let chunk = json!({
        "error": { "message": "no access", "code": 403 }
    });

    match chunk_to_events(&chunk, &mut state).expect_err("should fail") {
        crate::ProviderError::Auth(msg) => assert_eq!(msg, "403: no access"),
        other => panic!("expected Auth error, got {other:?}"),
    }
}

#[test]
fn test_chunk_to_events_string_code_variants() {
    let numeric_string = json!({ "error": { "message": "slow down", "code": "429" } });
    match chunk_to_events(&numeric_string, &mut ChunkState::default()).expect_err("should fail") {
        crate::ProviderError::RateLimited(msg) => assert_eq!(msg, "slow down"),
        other => panic!("expected RateLimited error, got {other:?}"),
    }

    let non_numeric = json!({ "error": { "message": "bad", "code": "invalid_request_error" } });
    match chunk_to_events(&non_numeric, &mut ChunkState::default()).expect_err("should fail") {
        crate::ProviderError::Http {
            status: 400,
            message,
        } => assert_eq!(message, "bad"),
        other => panic!("expected invalid request, got {other:?}"),
    }

    let out_of_range = json!({ "error": { "message": "weird", "code": 200 } });
    match chunk_to_events(&out_of_range, &mut ChunkState::default()).expect_err("should fail") {
        crate::ProviderError::Malformed(msg) => assert_eq!(msg, "weird"),
        other => panic!("expected Malformed error, got {other:?}"),
    }
}

#[test]
fn test_chunk_to_events_error_raw_object_and_truncation() {
    let object_raw = json!({
        "error": {
            "message": "Provider returned error",
            "code": 500,
            "metadata": { "raw": { "detail": "upstream exploded" } }
        }
    });
    match chunk_to_events(&object_raw, &mut ChunkState::default()).expect_err("should fail") {
        crate::ProviderError::Http { status, message } => {
            assert_eq!(status, 500);
            assert_eq!(
                message,
                "Provider returned error: {\"detail\":\"upstream exploded\"}"
            );
        }
        other => panic!("expected Http error, got {other:?}"),
    }

    let long_raw = "я".repeat(4000);
    let huge = json!({
        "error": { "message": "boom", "code": 500, "metadata": { "raw": long_raw } }
    });
    match chunk_to_events(&huge, &mut ChunkState::default()).expect_err("should fail") {
        crate::ProviderError::Http { message, .. } => {
            assert!(message.len() <= crate::stream_error::MAX_STREAM_ERROR_TEXT_BYTES + 4);
            assert!(message.ends_with('…'));
            // still valid UTF-8 with whole characters only
            assert!(message.chars().all(|c| c == '…'
                || c == 'я'
                || c == 'b'
                || c == 'o'
                || c == 'm'
                || c == ':'
                || c == ' '));
        }
        other => panic!("expected Http error, got {other:?}"),
    }
}

#[test]
fn test_chunk_to_events_error_raw_equal_to_message_not_duplicated() {
    let chunk = json!({
        "error": { "message": "same text", "metadata": { "raw": "  same text  " } }
    });
    match chunk_to_events(&chunk, &mut ChunkState::default()).expect_err("should fail") {
        crate::ProviderError::Rejected(msg) => assert_eq!(msg, "same text"),
        other => panic!("expected provider rejection, got {other:?}"),
    }
}

#[tokio::test]
async fn usage_without_content_still_identifies_the_served_model() {
    use futures::StreamExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    for (anthropic, body) in [
        (
            false,
            "data: {\"model\":\"served\",\"choices\":[],\"usage\":{\"prompt_tokens\":12}}\n\n",
        ),
        (
            true,
            "data: {\"type\":\"message_start\",\"message\":{\"model\":\"served\",\"usage\":{\"input_tokens\":12}}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"refusal\"}}\n\n",
        ),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0; 1024]).await.unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let response = reqwest::get(format!("http://{addr}/")).await.unwrap();
        let mut stream = if anthropic {
            crate::anthropic::stream::create_anthropic_event_stream(
                response,
                "alias".into(),
                30,
                Default::default(),
            )
        } else {
            crate::sse::create_event_stream_with_retry_after(
                response,
                "alias".into(),
                30,
                Default::default(),
                Default::default(),
            )
        };
        assert_eq!(
            stream.next().await.unwrap().unwrap(),
            StreamEvent::MessageStart {
                model: Some("served".into())
            }
        );
        assert!(
            matches!(stream.next().await, Some(Ok(StreamEvent::Usage(u))) if u.input_tokens == 12)
        );
        server.await.unwrap();
    }
}

#[tokio::test(flavor = "current_thread")]
async fn test_stream_chunks_skip_redact_when_trace_disabled() {
    use futures::StreamExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // No logger is installed in tests, so the trace level is disabled.
    assert!(!log::log_enabled!(log::Level::Trace));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await;
        let mut body = String::new();
        for _ in 0..100 {
            body.push_str("data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n");
        }
        body.push_str("data: [DONE]\n\n");
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(resp.as_bytes()).await;
    });

    let response = reqwest::get(format!("http://127.0.0.1:{port}/"))
        .await
        .expect("response");
    let before = crate::openai_compat::REDACT_CALLS.with(|c| c.get());
    let mut stream = crate::sse::create_event_stream_with_retry_after(
        response,
        "m".to_string(),
        30,
        pled_harness_types::Effort::default(),
        crate::retry::RetryAfterSignal::default(),
    );
    while stream.next().await.is_some() {}
    let after = crate::openai_compat::REDACT_CALLS.with(|c| c.get());
    assert_eq!(after, before, "redact must not run per chunk at Info level");
    let _ = server.await;
}

#[test]
fn test_sse_parser_reports_event_budget() {
    let mut parser = SseParser::with_max_buffer_bytes(4);
    assert!(
        parser
            .feed_checked(b"data")
            .expect("within budget")
            .is_empty()
    );
    match parser.feed_checked(b"!") {
        Err(crate::ProviderError::Malformed(message)) => {
            assert!(message.contains("4-byte"), "got {message}");
        }
        other => panic!("expected a bounded parser error, got {other:?}"),
    }

    let mut compatible = SseParser::with_max_buffer_bytes(4);
    assert!(compatible.feed(b"data!").is_empty());
}

#[test]
fn test_sse_response_budget_is_cumulative() {
    let mut budget = ResponseReadBudget::new(4);
    budget.consume(3).expect("within budget");
    match budget.consume(2) {
        Err(crate::ProviderError::Malformed(message)) => {
            assert!(message.contains("4-byte"), "got {message}");
        }
        other => panic!("expected a response budget error, got {other:?}"),
    }
}

#[test]
fn test_stream_retry_after_metadata_is_bounded() {
    let nested = json!({"response":{"error":{"code":"slow_down","retry_after":3}}});
    assert_eq!(
        retry_after_from_error(&nested),
        Some(std::time::Duration::from_secs(3))
    );
    let direct = json!({ "retry_after": 2 });
    assert_eq!(
        retry_after_from_error(&direct),
        Some(std::time::Duration::from_secs(2))
    );

    let headers = json!({
        "response_headers": { "Retry-After": "3" }
    });
    assert_eq!(
        retry_after_from_error(&headers),
        Some(std::time::Duration::from_secs(3))
    );
}

#[test]
fn test_usage_event_normalizes_disjoint_cached_tokens_without_double_counting() {
    assert_eq!(
        usage_event(150, 42, 0, 80),
        StreamEvent::Usage(Usage {
            input_tokens: 150,
            output_tokens: 42,
            reasoning_tokens: 0,
            cache_read_tokens: 80,
            cache_write_tokens: 0,
        })
    );
    assert_eq!(
        usage_event(12, 42, 0, 100),
        StreamEvent::Usage(Usage {
            input_tokens: 112,
            output_tokens: 42,
            reasoning_tokens: 0,
            cache_read_tokens: 100,
            cache_write_tokens: 0,
        })
    );
}
