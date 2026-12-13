use serde_json::{Value, json};

use super::{mark_user_messages, system_message};

fn msgs() -> Vec<Value> {
    vec![
        system_message("static", "dyn"),
        json!({"role": "user", "content": "q1"}),
        json!({"role": "assistant", "content": "a1", "tool_calls": []}),
        json!({"role": "tool", "tool_call_id": "x", "content": "r"}),
        json!({"role": "user", "content": "q2"}),
        json!({"role": "assistant", "content": "a2"}),
        json!({"role": "tool", "tool_call_id": "y", "content": "r2"}),
    ]
}

fn marked(messages: &[Value]) -> Vec<usize> {
    messages
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m["content"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|p| p.get("cache_control").is_some()))
        })
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn system_marker_sits_after_the_whole_system_prompt() {
    let m = system_message("static", "dyn");
    assert!(m["content"][0].get("cache_control").is_none());
    assert!(m["content"][1].get("cache_control").is_some());
    let m = system_message("static", "");
    assert!(m["content"][0].get("cache_control").is_some());
}

#[test]
fn only_requested_user_messages_are_marked_the_tail_is_automatic() {
    // A tool loop ends in tool results: the request-level marker covers them, so no
    // explicit marker is spent on the last user message.
    let mut m = msgs();
    mark_user_messages(&mut m, &[], 1);
    assert_eq!(marked(&m), vec![0]);
}

#[test]
fn requested_positions_snap_back_and_the_oldest_are_dropped_over_the_limit() {
    let mut m = msgs();
    mark_user_messages(&mut m, &[1, 4], 1);
    assert_eq!(marked(&m), vec![0, 1, 4]);
    // A tool message snaps back to the user message before it.
    let mut m = msgs();
    mark_user_messages(&mut m, &[3, 6], 1);
    assert_eq!(marked(&m), vec![0, 1, 4]);
    // System + automatic + used 1 more: room for one, the newest.
    let mut m = msgs();
    mark_user_messages(&mut m, &[1, 2, 4], 2);
    assert_eq!(marked(&m), vec![0, 4]);
    let mut m = msgs();
    mark_user_messages(&mut m, &[1], 3);
    assert_eq!(marked(&m), vec![0]);
}

mod wire {
    use std::collections::BTreeMap;

    use pled_harness_types::{
        CallId, ContentBlock, Message, ModelRoute, ProviderConfig, ProviderDefaults, Role,
        ToolDefinition,
    };
    use serde_json::Value;

    use crate::{CompletionRequest, OpenAiCompat, shared};

    fn provider(base_url: &str) -> OpenAiCompat {
        let cfg = ProviderConfig {
            base_url: base_url.to_string(),
            ..Default::default()
        };
        OpenAiCompat::new(
            "p",
            cfg,
            ProviderDefaults::default(),
            Some("k".to_string()),
            BTreeMap::new(),
        )
        .expect("valid provider")
    }

    fn history() -> Vec<Message> {
        vec![
            Message::user("q1"),
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::Reasoning {
                        text: "think".into(),
                        signature: None,
                    },
                    ContentBlock::ToolUse {
                        id: CallId::new("a"),
                        name: "read".into(),
                        input: serde_json::json!({}),
                    },
                ],
            ),
            Message::tool_result(CallId::new("a"), "r", false),
            Message::user("q2"),
        ]
    }

    fn body(base_url: &str, model: &str, breakpoints: Vec<usize>, cut: Option<usize>) -> Value {
        let mut messages = history();
        messages[1].meta.reasoning_route = Some(Box::new(ModelRoute::new("p", model)));
        let req = CompletionRequest {
            model: model.to_string(),
            system_static: "static".to_string(),
            system_dynamic: "dynamic".to_string(),
            messages: shared(messages),
            tools: vec![ToolDefinition {
                name: "read".into(),
                description: "read".into(),
                input_schema: serde_json::json!({"type":"object"}),
            }],
            cache_breakpoints: breakpoints,
            history_cut_at: cut,
            ..Default::default()
        };
        provider(base_url).build_body(&req)
    }

    fn has_marker(message: &Value) -> bool {
        message["content"]
            .as_array()
            .is_some_and(|parts| parts.iter().any(|p| p.get("cache_control").is_some()))
    }

    #[test]
    fn openrouter_anthropic_models_get_markers() {
        let b = body(
            "https://openrouter.ai/api/v1",
            "anthropic/claude-sonnet-4-6",
            vec![0],
            None,
        );
        let m = b["messages"].as_array().expect("messages");
        // system, q1, assistant, tool, q2: the system prompt and the requested q1; the
        // tail (here q2, in a tool loop a tool result) by the automatic breakpoint.
        assert!(has_marker(&m[0]) && has_marker(&m[1]));
        assert!(!has_marker(&m[2]) && !has_marker(&m[3]) && !has_marker(&m[4]));
        assert_eq!(b["cache_control"]["type"], "ephemeral");
    }

    #[test]
    fn openrouter_other_models_and_other_hosts_stay_plain() {
        let b = body(
            "https://openrouter.ai/api/v1",
            "openai/gpt-5.6",
            vec![0],
            None,
        );
        assert!(b["messages"][0]["content"].is_string());
        assert!(b.get("cache_control").is_none());
        let b = body(
            "https://llm.example.test/v1",
            "anthropic/claude",
            vec![0],
            None,
        );
        assert!(b["messages"][0]["content"].is_string());
        assert!(b["messages"][1]["content"].is_string());
    }

    #[test]
    fn deepseek_keeps_reasoning_content_on_every_tool_call_turn_after_a_cut() {
        let b = body(
            "https://api.deepseek.com",
            "deepseek-v4-pro",
            vec![],
            Some(2),
        );
        let assistant = b["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .find(|m| m["role"] == "assistant")
            .expect("assistant turn");
        assert!(assistant["tool_calls"].is_array());
        assert_eq!(assistant["reasoning_content"], "think");
    }
}
