use pled_harness_types::{CallId, ContentBlock, Effort, Message, Role};
use serde_json::Value;

use super::request::build_body;
use crate::{CompletionRequest, shared};

fn thinking(text: &str) -> ContentBlock {
    ContentBlock::Reasoning {
        text: text.to_string(),
        signature: Some(format!("sig-{text}")),
    }
}

fn tool_use(id: &str) -> ContentBlock {
    ContentBlock::ToolUse {
        id: CallId::new(id),
        name: "read".to_string(),
        input: serde_json::json!({}),
    }
}

fn assistant(blocks: Vec<ContentBlock>) -> Message {
    Message::new(Role::Assistant, blocks)
}

/// 0 user, 1 assistant(thinking, tool_use), 2 tool result, 3 assistant(thinking, text),
/// 4 user (a new turn starts), 5 assistant(thinking, tool_use), 6 tool result (in progress).
fn history() -> Vec<Message> {
    vec![
        Message::user("q1"),
        assistant(vec![thinking("t1"), tool_use("a")]),
        Message::tool_result(CallId::new("a"), "r1", false),
        assistant(vec![
            thinking("t3"),
            ContentBlock::Text {
                text: "done".into(),
            },
        ]),
        Message::user("q2"),
        assistant(vec![thinking("t5"), tool_use("b")]),
        Message::tool_result(CallId::new("b"), "r2", false),
    ]
}

fn request(messages: Vec<Message>, breakpoints: Vec<usize>, cut: Option<usize>) -> Value {
    request_with_system(messages, breakpoints, cut, "Sys")
}

fn request_with_system(
    messages: Vec<Message>,
    breakpoints: Vec<usize>,
    cut: Option<usize>,
    system: &str,
) -> Value {
    let req = CompletionRequest {
        model: "claude-sonnet-4-6".to_string(),
        system_static: system.to_string(),
        messages: shared(messages),
        cache_breakpoints: breakpoints,
        history_cut_at: cut,
        ..Default::default()
    };
    build_body(&req, true, Effort::Medium, false, None)
}

/// `(message, block)` of every `cache_control` in the messages.
fn marked(body: &Value) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (m, msg) in body["messages"].as_array().unwrap().iter().enumerate() {
        for (b, block) in msg["content"].as_array().unwrap().iter().enumerate() {
            if block.get("cache_control").is_some() {
                out.push((m, b));
            }
        }
    }
    out
}

fn thinking_count(body: &Value, message: usize) -> usize {
    body["messages"][message]["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["type"] == "thinking")
        .count()
}

#[test]
fn default_marks_system_and_last_block_only() {
    let body = request(history(), vec![], None);
    assert!(body["system"][0].get("cache_control").is_some());
    // Wire: 0 user, 1 assistant, 2 user(tool result), 3 assistant, 4 user, 5 assistant, 6 user.
    assert_eq!(marked(&body), vec![(6, 0)]);
}

#[test]
fn requested_breakpoints_land_on_the_end_of_those_messages() {
    let body = request(history(), vec![1, 3], None);
    // Message 1 ends in its tool_use (block 1), message 3 in its text (block 1).
    assert_eq!(marked(&body), vec![(1, 1), (3, 1), (6, 0)]);
}

#[test]
fn at_most_four_markers_and_the_oldest_requests_go_first() {
    let body = request(history(), vec![0, 1, 3, 5], None);
    // System + last + the two newest requests (3 and 5); 0 and 1 are dropped.
    assert_eq!(marked(&body), vec![(3, 1), (5, 1), (6, 0)]);
    // Without a system prompt one more fits.
    let body = request_with_system(history(), vec![0, 1, 3, 5], None, "");
    assert_eq!(marked(&body), vec![(1, 1), (3, 1), (5, 1), (6, 0)]);
}

#[test]
fn a_request_for_the_last_message_does_not_double_mark_it() {
    let body = request(history(), vec![6, 6, 3], None);
    assert_eq!(marked(&body), vec![(3, 1), (6, 0)]);
}

#[test]
fn out_of_range_indices_are_ignored() {
    let body = request(history(), vec![99], None);
    assert_eq!(marked(&body), vec![(6, 0)]);
}

#[test]
fn a_thinking_block_never_carries_the_marker() {
    let messages = vec![
        Message::user("q"),
        assistant(vec![ContentBlock::Text { text: "a".into() }, thinking("t")]),
        Message::user("q2"),
    ];
    let body = request(messages, vec![1], None);
    assert_eq!(marked(&body), vec![(1, 0), (2, 0)]);
}

#[test]
fn merged_same_role_turns_mark_the_block_the_message_ended_on() {
    let messages = vec![Message::user("a"), Message::user("b"), Message::user("c")];
    let body = request(messages, vec![0, 1], None);
    // One wire message of three text blocks: 0 ends on block 0, 1 on block 1, last on 2.
    assert_eq!(marked(&body), vec![(0, 0), (0, 1), (0, 2)]);
}

#[test]
fn a_message_without_blocks_stands_for_the_one_before() {
    let messages = vec![
        Message::user("q"),
        assistant(vec![ContentBlock::Text { text: "a".into() }]),
        assistant(vec![]),
        Message::user("q2"),
    ];
    let body = request(messages, vec![2], None);
    assert_eq!(marked(&body), vec![(1, 0), (2, 0)]);
}

#[test]
fn no_cut_keeps_every_thinking_block() {
    let body = request(history(), vec![], None);
    assert_eq!(thinking_count(&body, 1), 1);
    assert_eq!(thinking_count(&body, 3), 1);
    assert_eq!(thinking_count(&body, 5), 1);
}

#[test]
fn a_cut_drops_thinking_after_it_and_keeps_the_rest() {
    let body = request(history(), vec![], Some(3));
    assert_eq!(thinking_count(&body, 1), 1, "before the cut");
    assert_eq!(thinking_count(&body, 3), 0, "completed turn after the cut");
    assert_eq!(thinking_count(&body, 5), 1, "turn in progress");
    // The text of the cut message stays.
    assert_eq!(body["messages"][3]["content"][0]["text"], "done");
}

#[test]
fn a_cut_early_drops_every_completed_turn_after_it() {
    let body = request(history(), vec![], Some(1));
    assert_eq!(thinking_count(&body, 1), 0);
    assert_eq!(thinking_count(&body, 3), 0);
    assert_eq!(thinking_count(&body, 5), 1);
}

#[test]
fn a_cut_inside_the_turn_in_progress_drops_nothing() {
    let body = request(history(), vec![], Some(5));
    assert_eq!(thinking_count(&body, 1), 1);
    assert_eq!(thinking_count(&body, 3), 1);
    assert_eq!(thinking_count(&body, 5), 1);
}

#[test]
fn an_assistant_turn_left_empty_by_the_cut_disappears() {
    let messages = vec![
        Message::user("q1"),
        assistant(vec![thinking("only")]),
        Message::user("q2"),
    ];
    let body = request(messages, vec![], Some(1));
    // The two user turns merge into one wire message.
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert_eq!(body["messages"][0]["role"], "user");
}

#[test]
fn effort_update_never_lands_at_index_zero_or_trails_empty_message() {
    use pled_harness_types::EffortUpdate;

    let mut first = Message::user("hi");
    first.meta.effort_before = Some(EffortUpdate {
        from: Effort::Low,
        to: Effort::High,
    });
    let mut trailing_empty = assistant(vec![thinking("stripped")]);
    trailing_empty.meta.effort_before = Some(EffortUpdate {
        from: Effort::High,
        to: Effort::Max,
    });
    let req = CompletionRequest {
        model: "claude-opus-5".to_string(),
        system_static: "Sys".to_string(),
        messages: shared(vec![
            first,
            assistant(vec![ContentBlock::Text { text: "ok".into() }]),
            trailing_empty,
            Message::user("after"),
        ]),
        history_cut_at: Some(0),
        ..Default::default()
    };
    let body = super::request::build_body_for(
        "anthropic",
        "https://api.anthropic.com",
        &req,
        true,
        Effort::Medium,
        false,
        None,
    );
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs[0]["role"], "user");
    assert_eq!(msgs.last().unwrap()["role"], "user");
    assert_eq!(msgs.last().unwrap()["content"][0]["text"], "after");
    assert!(msgs.iter().all(|m| m["role"] != "system"));
}
