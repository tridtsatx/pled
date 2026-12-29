use std::collections::HashSet;

use pled_harness_types::{CallId, StopReason, StreamEvent, Usage};
use serde_json::json;

use super::*;
use crate::antigravity::events::{map_prompt_response, map_session_update};
use crate::{ImageInput, TransportEvent, UserInput};

#[test]
fn strip_prefix_and_permission_policy() {
    assert_eq!(strip_mcp_p_prefix("mcp_p_read_file"), Some("read_file"));
    assert_eq!(strip_mcp_p_prefix("mcp__p__bash"), Some("bash"));
    assert_eq!(
        strip_mcp_p_prefix("mcp_p_a1b2c3d4_read_file"),
        Some("read_file")
    );
    assert_eq!(strip_mcp_p_prefix("mcp__p_deadbeef__edit"), Some("edit"));
    assert_eq!(strip_mcp_p_prefix("p/grep"), Some("grep"));
    assert_eq!(strip_mcp_p_prefix("p:glob"), Some("glob"));
    assert_eq!(strip_mcp_p_prefix("mcp_echo_echo_x"), None);
    assert_eq!(strip_mcp_p_prefix("run_command"), None);
    assert_eq!(strip_mcp_p_prefix("mcp_p_"), None);

    // With explicit allow-list.
    let allowed = vec!["read_file".to_string(), "bash".to_string()];
    assert!(is_tool_permitted("mcp_p_read_file", &allowed, false));
    assert!(is_tool_permitted("mcp__p__bash", &allowed, false));
    assert!(!is_tool_permitted("mcp_p_write_file", &allowed, false));
    assert!(!is_tool_permitted("run_command", &allowed, false));
    assert!(!is_tool_permitted("mcp_other_read_file", &allowed, false));
    assert!(!is_tool_permitted("search_web", &allowed, false));
    assert!(is_tool_permitted("search_web", &allowed, true));
    assert!(!is_tool_permitted("run_command", &allowed, true));

    // With empty allow-list, any `p` tool is allowed; everything else rejected.
    assert!(is_tool_permitted("mcp_p_anything", &[], false));
    assert!(!is_tool_permitted("run_command", &[], false));
    assert!(is_tool_permitted("search_web", &[], true));

    let opts = vec![
        PermissionOption {
            option_id: "allow".to_string(),
            kind: "allow_once".to_string(),
        },
        PermissionOption {
            option_id: "deny".to_string(),
            kind: "reject_once".to_string(),
        },
    ];
    assert_eq!(
        build_permission_response(&opts, true),
        json!({"outcome": {"outcome": "selected", "optionId": "allow"}})
    );
    assert_eq!(
        build_permission_response(&opts, false),
        json!({"outcome": {"outcome": "selected", "optionId": "deny"}})
    );
}

#[test]
fn map_updates_and_prompt_usage_convention() {
    let mut tool_idx = 0;
    let mut native_ids = HashSet::new();

    let text_ev = map_session_update(
        &json!({
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "hello"}
        }),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(
        text_ev,
        vec![TransportEvent::Stream(StreamEvent::TextDelta {
            text: "hello".to_string()
        })]
    );

    let thought_ev = map_session_update(
        &json!({
            "sessionUpdate": "agent_thought_chunk",
            "content": {"type": "text", "text": "thinking..."}
        }),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(
        thought_ev,
        vec![TransportEvent::Stream(StreamEvent::ReasoningDelta {
            text: "thinking...".to_string()
        })]
    );

    let tool_ev = map_session_update(
        &json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_1",
            "name": "mcp_p_echo_x",
            "title": "Run mcp_p_echo_x"
        }),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(
        tool_ev,
        vec![TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new("call_1"),
            name: "echo_x".to_string(),
        })]
    );
    assert_eq!(tool_idx, 1);

    // A context observation is not the priceable input of a request, but `size`
    // reports the live context window even when `used` is 0.
    assert_eq!(
        map_session_update(
            &json!({"sessionUpdate": "usage_update", "used": 0, "size": 1048576}),
            &mut tool_idx,
            &mut native_ids,
        ),
        vec![TransportEvent::ContextWindow(1_048_576)]
    );
    let usage_ev = map_session_update(
        &json!({"sessionUpdate": "usage_update", "used": 9783, "size": 1048576}),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(
        usage_ev,
        vec![
            TransportEvent::ContextTokens(9783),
            TransportEvent::ContextWindow(1_048_576),
        ]
    );
    assert_eq!(
        map_prompt_response(&json!({"stopReason":"end_turn"})).unwrap(),
        TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default()
        }
    );

    // Live capture from traffic-A.jsonl line 32:
    // inputTokens=11931, cachedReadTokens=7530, outputTokens=325, totalTokens=19786.
    // Pled Harness convention: input_tokens includes cached reads & writes (11931 + 7530 = 19461).
    let turn_end = map_prompt_response(&json!({
        "stopReason": "end_turn",
        "usage": {
            "inputTokens": 11931,
            "outputTokens": 325,
            "cachedReadTokens": 7530,
            "cachedWriteTokens": 0,
            "thoughtTokens": 177,
            "totalTokens": 19786
        }
    }))
    .unwrap();
    assert_eq!(
        turn_end,
        TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage {
                input_tokens: 19461,
                output_tokens: 325,
                reasoning_tokens: 177,
                cache_read_tokens: 7530,
                cache_write_tokens: 0,
            },
        }
    );
}

#[test]
fn build_prompt_blocks_with_seed_and_images() {
    let input = UserInput {
        text: "Next question".to_string(),
        images: vec![ImageInput {
            media_type: "image/png".to_string(),
            data_base64: "aGVsbG8=".to_string(),
        }],
    };
    let blocks = build_prompt_blocks(&input, Some("Summary so far"));
    assert_eq!(
        blocks,
        vec![
            json!({"type": "text", "text": "<context>\nSummary so far\n</context>\n\nNext question"}),
            json!({"type": "image", "data": "aGVsbG8=", "mimeType": "image/png"}),
        ]
    );
}

#[test]
fn tool_call_forwards_raw_input_and_args_without_tool_summary() {
    let mut tool_idx = 0;
    let mut native_ids = HashSet::new();

    // Parallel same-name calls with `rawInput` containing `toolSummary`.
    let ev1 = map_session_update(
        &json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_1",
            "name": "mcp_p_read_file",
            "rawInput": {"path": "a.rs", "toolSummary": "Read a.rs"},
            "args": {"path": "a.rs", "toolSummary": "Read a.rs"}
        }),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(
        ev1,
        vec![
            TransportEvent::Stream(StreamEvent::ToolCallStart {
                index: 0,
                id: CallId::new("call_1"),
                name: "read_file".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
                index: 0,
                delta: r#"{"path":"a.rs"}"#.to_string(),
            }),
        ]
    );

    // Fallback to `args` when `rawInput` is absent (or empty object).
    let ev2 = map_session_update(
        &json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_2",
            "name": "mcp_p_read_file",
            "rawInput": {},
            "args": {"path": "b.rs", "toolSummary": "Read b.rs"}
        }),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(
        ev2,
        vec![
            TransportEvent::Stream(StreamEvent::ToolCallStart {
                index: 1,
                id: CallId::new("call_2"),
                name: "read_file".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
                index: 1,
                delta: r#"{"path":"b.rs"}"#.to_string(),
            }),
        ]
    );
}

#[test]
fn native_tool_call_updates_emit_results_and_ignore_mcp_updates() {
    let mut tool_idx = 0;
    let mut native_ids = HashSet::new();

    let start_mcp = map_session_update(
        &json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "mcp_1",
            "name": "mcp_p_read_file",
            "rawInput": {"path": "a.rs"}
        }),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(start_mcp.len(), 2);
    assert!(
        map_session_update(
            &json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "mcp_1",
                "status": "completed",
                "content": [{"type": "content", "content": {"type": "text", "text": "ignored"}}]
            }),
            &mut tool_idx,
            &mut native_ids,
        )
        .is_empty()
    );

    let start_native = map_session_update(
        &json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "web_1",
            "name": "search_web",
            "rawInput": {"query": "rust acp"}
        }),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(start_native.len(), 2);
    assert!(
        map_session_update(
            &json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "web_1",
                "status": "in_progress"
            }),
            &mut tool_idx,
            &mut native_ids,
        )
        .is_empty()
    );
    assert_eq!(
        map_session_update(
            &json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "web_1",
                "status": "completed",
                "content": [{"type": "content", "content": {"type": "text", "text": "search summary"}}]
            }),
            &mut tool_idx,
            &mut native_ids,
        ),
        vec![TransportEvent::NativeToolResult {
            call_id: CallId::new("web_1"),
            output: "search summary".to_string(),
            is_error: false,
        }]
    );

    // Failed native call using rawOutput fallback.
    let _ = map_session_update(
        &json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "web_2",
            "name": "search_web",
            "rawInput": {"query": "fail"}
        }),
        &mut tool_idx,
        &mut native_ids,
    );
    assert_eq!(
        map_session_update(
            &json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "web_2",
                "status": "failed",
                "rawOutput": {"error": "search unavailable"}
            }),
            &mut tool_idx,
            &mut native_ids,
        ),
        vec![TransportEvent::NativeToolResult {
            call_id: CallId::new("web_2"),
            output: "search unavailable".to_string(),
            is_error: true,
        }]
    );
}

#[test]
fn parses_capabilities_and_builds_http_mcp_headers_array_and_eager_meta() {
    let init = json!({
        "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.26" },
        "agentCapabilities": {
            "loadSession": true,
            "mcpCapabilities": { "http": true },
            "sessionCapabilities": { "resume": {}, "fork": {}, "close": {} },
            "promptCapabilities": { "audio": false },
            "_meta": { "antigravity": { "systemPrompt": { "append": true } } }
        }
    });
    let caps = parse_initialize_result(&init);
    assert_eq!(caps.server_version, Some(AgyVersion::new(1, 5, 26)));
    assert!(caps.load_session);
    assert!(caps.resume_session);
    assert!(caps.fork_session);
    assert!(caps.close_session);
    assert!(caps.mcp_http);
    assert!(!caps.audio_prompt);
    assert!(caps.system_prompt_append);

    let spec = SessionSpec {
        cwd: std::path::PathBuf::from("/tmp/proj"),
        model: "gemini-4-neon".to_string(),
        effort: None,
        system: crate::SystemPrompt {
            stable: "S".to_string(),
            dynamic: String::new(),
        },
        mcp: crate::McpServerSpec {
            command: std::path::PathBuf::from("/usr/bin/pled"),
            args: vec!["mcp-bridge".to_string()],
            tools: vec!["read".to_string()],
            http: Some(crate::McpHttpEndpoint {
                url: "http://127.0.0.1:4321/mcp/abc".to_string(),
                bearer_token: "tok123".to_string(),
            }),
        },
        native_web_search: false,
        resume: None,
        fork_from: None,
        seed: None,
    };
    let params = build_new_session_params(&spec, true);
    assert_eq!(params["mcpServers"][0]["type"], "http");
    assert_eq!(params["mcpServers"][0]["name"], "p");
    assert_eq!(
        params["mcpServers"][0]["url"],
        "http://127.0.0.1:4321/mcp/abc"
    );
    assert_eq!(
        params["mcpServers"][0]["headers"],
        json!([{ "name": "Authorization", "value": "Bearer tok123" }])
    );
    assert_eq!(
        params["_meta"]["antigravity"]["eagerMcpServers"],
        json!(["p"])
    );
    assert!(params["_meta"]["antigravity"].get("systemPrompt").is_none());

    let fork = build_fork_session_params("parent-1", &spec, true);
    assert_eq!(fork["sessionId"], "parent-1");
}
