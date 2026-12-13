use pled_harness_types::{CallId, StopReason, StreamEvent, Usage};
use serde_json::json;

use super::*;
use crate::{ImageInput, TransportEvent, UserInput};

#[test]
fn strip_prefix_and_permission_policy() {
    assert_eq!(strip_mcp_p_prefix("mcp_p_read_file"), Some("read_file"));
    assert_eq!(strip_mcp_p_prefix("mcp__p__bash"), Some("bash"));
    assert_eq!(strip_mcp_p_prefix("mcp_echo_echo_x"), None);
    assert_eq!(strip_mcp_p_prefix("run_command"), None);
    assert_eq!(strip_mcp_p_prefix("mcp_p_"), None);

    // With explicit allow-list.
    let allowed = vec!["read_file".to_string(), "bash".to_string()];
    assert!(is_tool_permitted("mcp_p_read_file", &allowed));
    assert!(is_tool_permitted("mcp__p__bash", &allowed));
    assert!(!is_tool_permitted("mcp_p_write_file", &allowed));
    assert!(!is_tool_permitted("run_command", &allowed));
    assert!(!is_tool_permitted("mcp_other_read_file", &allowed));

    // With empty allow-list, any `p` tool is allowed; everything else rejected.
    assert!(is_tool_permitted("mcp_p_anything", &[]));
    assert!(!is_tool_permitted("run_command", &[]));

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

    let text_ev = map_session_update(
        &json!({
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "hello"}
        }),
        &mut tool_idx,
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

    // A context observation is not the priceable input of a request.
    assert!(
        map_session_update(
            &json!({"sessionUpdate": "usage_update", "used": 0, "size": 1048576}),
            &mut tool_idx,
        )
        .is_empty()
    );
    let usage_ev = map_session_update(
        &json!({"sessionUpdate": "usage_update", "used": 9783, "size": 1048576}),
        &mut tool_idx,
    );
    assert_eq!(usage_ev, vec![TransportEvent::ContextTokens(9783)]);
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
