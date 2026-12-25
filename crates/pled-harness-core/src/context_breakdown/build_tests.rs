use std::sync::Arc;

use pled_harness_types::{CallId, ContentBlock, ContextKind, Message, Role};
use serde_json::{Value, json};

use super::*;

fn rows(messages: Vec<Message>) -> Vec<(u64, Arc<Message>)> {
    messages
        .into_iter()
        .enumerate()
        .map(|(i, m)| (i as u64, Arc::new(m)))
        .collect()
}

/// assistant tool call + its result message
fn pair(name: &str, input: Value, result: &str) -> (CallId, Vec<Message>) {
    let id = CallId::generate();
    (
        id.clone(),
        vec![
            Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: id.clone(),
                    name: name.into(),
                    input,
                }],
            ),
            Message::tool_result(id, result, false),
        ],
    )
}

fn assistant(text: &str) -> Message {
    Message::new(
        Role::Assistant,
        vec![ContentBlock::Text { text: text.into() }],
    )
}

fn prompt<'a>(dynamic: Option<&'a str>) -> PromptParts<'a> {
    PromptParts {
        system_static: "static rules",
        dynamic,
        tool_names: vec!["read", "edit"],
        tool_tokens: 40,
    }
}

fn history<'a>(rows: &'a [(u64, Arc<Message>)], wire_len: usize) -> HistoryParts<'a> {
    HistoryParts {
        summary: None,
        rows,
        wire_len,
    }
}

fn mark_of<'a>(b: &'a ContextBreakdown, id: &CallId) -> Option<&'a str> {
    b.items
        .iter()
        .find(|i| i.id == format!("t:{id}"))
        .and_then(|i| i.mark.as_deref())
}

#[test]
fn the_dynamic_prompt_splits_into_system_tools_files_and_memory() {
    let dynamic = "## Environment\n- Working directory: /w\n\n## Project Instructions\nAlready loaded.\n# /w/AGENTS.md\n\nrules\n\n# /w/CLAUDE.md\n\nmore\n\n# Memory (project)\n\npinned fact\n\n## Skills\n- a: b\n\n## Tools\n- read: reads\n";
    let b = build(&prompt(Some(dynamic)), &history(&[], 0));
    let kinds: Vec<ContextKind> = b.items.iter().map(|i| i.kind).collect();
    assert_eq!(
        kinds,
        [
            ContextKind::System,
            ContextKind::Tools,
            ContextKind::Files,
            ContextKind::Memory
        ]
    );
    let files = &b.items[2];
    assert_eq!(files.note.as_deref(), Some("AGENTS.md, CLAUDE.md"));
    assert!(!files.label.is_empty());
    assert!(b.prompt_complete);
    assert_eq!(
        b.total_tokens,
        b.items.iter().map(|i| i.tokens).sum::<u32>()
    );
}

#[test]
fn without_a_rendered_prompt_only_static_rules_and_tools_count() {
    let b = build(&prompt(None), &history(&[], 0));
    assert!(!b.prompt_complete);
    assert_eq!(b.items.len(), 2);
    assert!(b.items[1].tokens >= 40);
}

#[test]
fn history_becomes_user_reply_and_tool_items_whose_tokens_add_up() {
    let (call, mut tool) = pair("read", json!({"path": "a.rs"}), &"x".repeat(400));
    let mut msgs = vec![Message::user("fix the bug")];
    msgs.append(&mut tool);
    msgs.push(assistant("done, here is what changed"));
    let rows = rows(msgs);
    let b = build(&prompt(None), &history(&rows, 0));
    let history_items: Vec<_> = b.items.iter().skip(2).collect();
    assert_eq!(history_items.len(), 3);
    assert_eq!(history_items[0].kind, ContextKind::User);
    assert_eq!(history_items[0].label, "Turn 1 · your message");
    assert_eq!(history_items[1].kind, ContextKind::Tool);
    assert_eq!(history_items[1].id, format!("t:{call}"));
    assert!(history_items[1].label.starts_with("Read a.rs"));
    assert!(
        history_items[1].tokens >= 100,
        "the 400 chars of the result count"
    );
    assert_eq!(history_items[2].kind, ContextKind::Assistant);
    let from_messages: u32 = rows.iter().map(|(_, m)| m.estimate_tokens()).sum();
    let from_items: u32 = history_items.iter().map(|i| i.tokens).sum();
    assert!(
        from_items.abs_diff(from_messages) <= 3,
        "{from_items} vs {from_messages}: only per-block rounding may differ"
    );
}

#[test]
fn a_read_of_a_file_edited_later_is_marked_stale_and_a_fresh_read_is_not() {
    let (stale, mut a) = pair("read", json!({"path": "src/a.rs"}), "old text");
    let (_, mut edit) = pair("edit", json!({"path": "src/a.rs"}), "edited");
    let (fresh, mut b_read) = pair("read", json!({"path": "src/a.rs"}), "new text");
    let mut msgs = vec![Message::user("go")];
    msgs.append(&mut a);
    msgs.append(&mut edit);
    msgs.append(&mut b_read);
    let rows = rows(msgs);
    let b = build(&prompt(None), &history(&rows, 0));
    assert!(mark_of(&b, &stale).is_some_and(|m| m.starts_with("Stale")));
    assert_eq!(mark_of(&b, &fresh), None);
    assert!(b.prunable_tokens(&[]) > 0);
}

#[test]
fn lazy_calls_mark_stale_reads_and_identify_subagent_results() {
    let (stale, mut msgs) = pair(
        "tool",
        json!({"name":"read","input":{"path":"a.rs"}}),
        "old",
    );
    let (_, edit) = pair("tool", json!({"name":"multi_edit","path":"a.rs"}), "edited");
    let (_, agent) = pair("tool", json!({"name":"agent","input":{}}), "report");
    msgs.extend(edit);
    msgs.extend(agent);
    let rows = rows(msgs);
    let b = build(&prompt(None), &history(&rows, 0));
    assert!(mark_of(&b, &stale).is_some_and(|m| m.starts_with("Stale")));
    assert!(
        b.items
            .iter()
            .any(|i| i.label == "Read a.rs" && i.mark.is_some())
    );
    assert!(b.items.iter().any(|i| i.label == "Edit a.rs"));
    assert!(b.items.iter().any(|i| i.kind == ContextKind::Agent));
}

#[test]
fn a_search_is_superseded_only_when_every_found_file_was_read_in_full() {
    let (search, mut s) = pair(
        "grep",
        json!({"pattern": "foo"}),
        "a.rs:3:foo()\nb.rs:9:foo()",
    );
    let (_, mut read_a) = pair("read", json!({"path": "a.rs"}), "A");
    read_a[1].meta.full_reads.push("a.rs".into());
    let (_, mut read_b_part) = pair(
        "read",
        json!({"path": "b.rs", "offset": 1, "limit": 5}),
        "B",
    );
    let mut msgs = vec![Message::user("go")];
    msgs.append(&mut s);
    msgs.append(&mut read_a);
    msgs.append(&mut read_b_part);
    let rows_partial = rows(msgs.clone());
    let b = build(&prompt(None), &history(&rows_partial, 0));
    assert_eq!(mark_of(&b, &search), None, "b.rs was only read in part");

    let (_, mut read_b) = pair("read", json!({"path": "./b.rs"}), "B");
    read_b[1].meta.full_reads.push("b.rs".into());
    msgs.append(&mut read_b);
    let rows_full = rows(msgs);
    let b = build(&prompt(None), &history(&rows_full, 0));
    assert!(mark_of(&b, &search).is_some_and(|m| m.starts_with("Superseded")));
}

#[test]
fn only_a_long_passing_test_log_with_a_reply_after_it_is_marked() {
    let pass = format!(
        "{}\ntest result: ok. 148 passed; 0 failed",
        "running test\n".repeat(300)
    );
    let fail = format!(
        "{}\ntest result: FAILED. 1 failed",
        "running test\n".repeat(300)
    );
    let (passing, mut p) = pair("bash", json!({"command": "cargo test -p x"}), &pass);
    let (failing, mut f) = pair("bash", json!({"command": "cargo test -p y"}), &fail);
    let (short, mut sh) = pair(
        "bash",
        json!({"command": "cargo test -p z"}),
        "test result: ok. 1 passed",
    );
    let mut msgs = vec![Message::user("test it")];
    msgs.append(&mut p);
    msgs.append(&mut f);
    msgs.append(&mut sh);
    let before_reply = rows(msgs.clone());
    let b = build(&prompt(None), &history(&before_reply, 0));
    assert_eq!(mark_of(&b, &passing), None, "no reply has used the log yet");

    msgs.push(assistant("all green except y"));
    let rows = rows(msgs);
    let b = build(&prompt(None), &history(&rows, 0));
    assert!(mark_of(&b, &passing).is_some_and(|m| m.starts_with("Passing test log")));
    assert_eq!(mark_of(&b, &failing), None);
    assert_eq!(mark_of(&b, &short), None);
}

#[test]
fn the_cache_breakpoint_follows_what_was_sent() {
    let rows = rows(vec![
        Message::user("a".repeat(400)),
        assistant(&"b".repeat(400)),
        Message::user("fresh question"),
    ]);
    let none = build(&prompt(None), &history(&rows, 0));
    assert_eq!(
        none.breakpoints.len(),
        1,
        "only the static prefix before any request"
    );
    let sent = build(&prompt(None), &history(&rows, 2));
    assert_eq!(sent.breakpoints.len(), 2);
    let static_at = sent.breakpoints[0].at_tokens;
    let last_at = sent.breakpoints[1].at_tokens;
    assert!(
        last_at >= static_at + 200,
        "two 100-token messages sit before it"
    );
    assert!(
        last_at < sent.total_tokens,
        "the fresh message is not cached yet"
    );
}

#[test]
fn a_long_history_folds_unmarked_old_items_and_keeps_marked_ones() {
    let (stale, mut a) = pair("read", json!({"path": "a.rs"}), "old");
    let (_, mut edit) = pair("edit", json!({"path": "a.rs"}), "ok");
    let mut msgs = vec![Message::user("go")];
    msgs.append(&mut a);
    msgs.append(&mut edit);
    for i in 0..(MAX_CONTEXT_ITEMS + 50) {
        msgs.push(Message::user(format!("question {i}")));
    }
    let rows = rows(msgs);
    let b = build(&prompt(None), &history(&rows, 0));
    assert!(b.items.len() <= MAX_CONTEXT_ITEMS);
    assert!(
        b.items.iter().any(|i| i.id.starts_with("older:")),
        "the oldest unmarked items were folded"
    );
    assert!(
        mark_of(&b, &stale).is_some(),
        "a marked item is never folded away"
    );
    let from_items = b.total_tokens;
    let from_rows: u32 = rows.iter().map(|(_, m)| m.estimate_tokens()).sum::<u32>() + 40;
    assert!(from_items > 0 && from_rows > 0);
}

#[test]
fn stubbed_results_are_counted_as_pruned_and_never_marked_again() {
    // Long enough that its stub is smaller: a stub that would grow the result is never
    // written (`compaction::shrinking_stub`).
    let old = "old line\n".repeat(200);
    let (id, mut a) = pair("read", json!({"path": "a.rs"}), &old);
    let (_, mut edit) = pair("edit", json!({"path": "a.rs"}), "ok");
    let mut msgs = vec![Message::user("go")];
    msgs.append(&mut a);
    msgs.append(&mut edit);
    let rows_raw = rows(msgs);
    let messages: Vec<Arc<Message>> = rows_raw.iter().map(|(_, m)| m.clone()).collect();
    let targets = [id.clone()].into_iter().collect();
    let pruned = crate::compaction::shake_calls(&messages, &targets);
    assert_eq!(pruned.results, 1);
    let pruned_rows: Vec<(u64, Arc<Message>)> = pruned
        .messages
        .into_iter()
        .enumerate()
        .map(|(i, m)| (i as u64, m))
        .collect();
    let b = build(&prompt(None), &history(&pruned_rows, 0));
    assert_eq!(b.pruned_items, 1);
    assert_eq!(mark_of(&b, &id), None);
}

#[test]
fn injected_reports_with_attributes_get_proper_labels_marks_and_pruned_count() {
    use pled_harness_types::MessageKind;

    let task = Message::user(format!(
        "<task_finished id=\"tsk_1\" label=\"cargo build\" exit=\"0\" duration=\"12s\">\n{}\n</task_finished>",
        "line\n".repeat(350)
    ))
    .with_kind(MessageKind::Injected)
    .hidden();
    let agent = Message::user(format!(
        "<agent_finished id=\"agt_1\" name=\"reviewer\">\n{}\n</agent_finished>",
        "note\n".repeat(350)
    ))
    .with_kind(MessageKind::Injected)
    .hidden();
    let stubbed = marks::stub_injected_message(&agent).expect("agent stub");
    let msgs = vec![
        Message::user("go"),
        task,
        stubbed,
        assistant("first reply"),
        assistant("second reply"),
    ];
    let rows = rows(msgs);
    let b = build(&prompt(None), &history(&rows, 0));
    let task_item = b
        .items
        .iter()
        .find(|i| i.label == "Background task result")
        .expect("task label");
    assert!(task_item.mark.is_some(), "stale task injection is marked");
    let agent_item = b
        .items
        .iter()
        .find(|i| i.label == "Subagent result")
        .expect("agent label");
    assert_eq!(
        agent_item.mark, None,
        "already pruned injection not re-marked"
    );
    assert_eq!(b.pruned_items, 1);
}

#[test]
fn cache_milestones_appear_between_static_prefix_and_last_request() {
    let rows = rows(vec![
        Message::user("a".repeat(800)),
        assistant(&"b".repeat(800)),
        Message::user("c".repeat(800)),
    ]);
    let b = build_with_milestones(&prompt(None), &history(&rows, 3), &[], &[150, 350, 9_999]);
    let labels: Vec<&str> = b.breakpoints.iter().map(|bp| bp.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Static prefix",
            "Cache milestone",
            "Cache milestone",
            "Last request"
        ]
    );
    assert!(b.breakpoints[0].at_tokens < b.breakpoints[1].at_tokens);
    assert!(b.breakpoints[1].at_tokens < b.breakpoints[2].at_tokens);
    assert!(b.breakpoints[2].at_tokens < b.breakpoints[3].at_tokens);
}
