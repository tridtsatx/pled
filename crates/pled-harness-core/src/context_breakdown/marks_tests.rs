use std::sync::Arc;

use pled_harness_types::{CallId, ContentBlock, Message, Role};
use serde_json::{Value, json};

use super::rules::paths_of;
use super::*;

fn rows(messages: Vec<Message>) -> Vec<(u64, Arc<Message>)> {
    messages
        .into_iter()
        .enumerate()
        .map(|(i, m)| (i as u64, Arc::new(m)))
        .collect()
}

fn call_msgs(name: &str, input: Value, result: &str, is_error: bool) -> (CallId, Vec<Message>) {
    let id = CallId::generate();
    let msgs = vec![
        Message::new(
            Role::Assistant,
            vec![ContentBlock::ToolUse {
                id: id.clone(),
                name: name.into(),
                input,
            }],
        ),
        Message::tool_result(id.clone(), result, is_error),
    ];
    (id, msgs)
}

fn ok(name: &str, input: Value, result: &str) -> (CallId, Vec<Message>) {
    call_msgs(name, input, result, false)
}

fn reply(text: &str) -> Message {
    Message::new(
        Role::Assistant,
        vec![ContentBlock::Text { text: text.into() }],
    )
}

/// Marks over `parts` (each a call's messages or a lone message), in order.
fn marks_of(parts: Vec<Vec<Message>>) -> HashMap<CallId, String> {
    let rows = rows(parts.into_iter().flatten().collect());
    let calls = collect(&rows);
    marked(&rows, &calls)
}

fn big(n: usize) -> String {
    "x".repeat(n)
}

fn replies(n: usize) -> Vec<Vec<Message>> {
    (0..n).map(|i| vec![reply(&format!("reply {i}"))]).collect()
}

#[test]
fn glob_with_counter_and_footer_lines_is_still_superseded() {
    let (search, s) = ok(
        "glob",
        json!({"path": "src"}),
        "a.rs\nb.rs\n— 0 more\n[pled #c4] ctx 12K/200K\n[... 3 omitted ...]",
    );
    let (_, mut read_a) = ok("read", json!({"path": "src/a.rs"}), "A");
    read_a[1].meta.full_reads.push("src/a.rs".into());
    let (_, mut read_b) = ok("read", json!({"path": "src/b.rs"}), "B");
    read_b[1].meta.full_reads.push("src/b.rs".into());
    let m = marks_of(vec![vec![Message::user("go")], s, read_a, read_b]);
    assert!(m[&search].starts_with("Superseded"), "{m:?}");
}

#[test]
fn found_files_skips_counter_and_footer_lines() {
    let text = "[pled #c9] ctx 1K/2K\na.rs\n— 5 more files\n[... cut ...]\nb.rs\n";
    assert_eq!(found_files("glob", text), ["a.rs", "b.rs"]);
    let grep = "a.rs:3:x\n— stopped at max_results=80\n[pled #c1] ctx\n";
    assert_eq!(found_files("grep", grep), ["a.rs"]);
}

#[test]
fn a_read_is_stale_after_a_later_plain_read_of_the_same_file() {
    let (first, a) = ok("read", json!({"path": "./a.rs"}), "A");
    let (second, b) = ok("read", json!({"path": "a.rs"}), "A");
    let m = marks_of(vec![a, b]);
    assert!(m[&first].starts_with("Superseded"), "{m:?}");
    assert!(!m.contains_key(&second));
}

#[test]
fn a_later_partial_read_does_not_supersede_a_full_one() {
    let (first, a) = ok("read", json!({"path": "a.rs"}), "A");
    let (_, b) = ok(
        "read",
        json!({"path": "a.rs", "offset": 10, "limit": 5}),
        "B",
    );
    let (_, c) = ok("read", json!({"path": "a.rs", "symbol": "foo"}), "C");
    assert!(!marks_of(vec![a, b, c]).contains_key(&first));
}

#[test]
fn a_read_is_stale_after_a_multi_edit_naming_its_file_in_files() {
    let (read, r) = ok("read", json!({"path": "src/b.rs"}), "old");
    let (_, edit) = ok(
        "multi_edit",
        json!({"files": [{"path": "src/a.rs", "ops": []}, {"path": "src/b.rs", "ops": []}]}),
        "ok",
    );
    let m = marks_of(vec![r, edit]);
    assert!(m[&read].starts_with("Stale"), "{m:?}");
}

#[test]
fn a_read_is_stale_after_an_edit_inside_a_batch() {
    let (read, r) = ok("read", json!({"path": "a.rs"}), "old");
    let (_, batch) = ok(
        "batch",
        json!({"ops": [{"tool": "edit", "input": {"path": "a.rs"}}]}),
        "ok",
    );
    assert!(marks_of(vec![r, batch])[&read].starts_with("Stale"));
}

#[test]
fn a_failed_edit_does_not_make_a_read_stale() {
    let (read, r) = ok("read", json!({"path": "a.rs"}), "text");
    let (_, edit) = call_msgs("edit", json!({"path": "a.rs"}), &big(50), true);
    assert!(!marks_of(vec![r, edit]).contains_key(&read));
}

#[test]
fn paths_of_reads_path_file_path_and_files_entries() {
    assert_eq!(paths_of(&json!({"path": "a"})), ["a"]);
    assert_eq!(paths_of(&json!({"file_path": "b"})), ["b"]);
    assert_eq!(
        paths_of(&json!({"files": [{"path": "c"}, "d", {"x": 1}, 3]})),
        ["c", "d"]
    );
    assert!(paths_of(&json!({"files": "src/**/*.rs"})).is_empty());
    assert!(paths_of(&json!({})).is_empty());
}

#[test]
fn a_repeated_search_supersedes_the_first_and_a_big_old_one_ages_out() {
    let (first, a) = ok("grep", json!({"pattern": "foo"}), "a.rs:1:foo");
    let (second, b) = ok("grep", json!({"pattern": "foo"}), "a.rs:1:foo");
    let (other, c) = ok("grep", json!({"pattern": "bar"}), "a.rs:1:bar");
    let m = marks_of(vec![a, b, c]);
    assert!(m[&first].starts_with("Superseded"));
    assert!(!m.contains_key(&second) && !m.contains_key(&other));

    let long = format!("a.rs:1:{}", big(900));
    for tool in ["grep", "ls", "symbols", "glob"] {
        let (old, s) = ok(tool, json!({"path": "src"}), &long);
        let mut parts = vec![s];
        assert!(marks_of(parts.clone()).is_empty());
        parts.extend(replies(2));
        assert!(marks_of(parts.clone()).is_empty(), "{tool}: two replies");
        parts.extend(replies(1));
        assert!(marks_of(parts)[&old].starts_with("Old search"), "{tool}");
    }
}

#[test]
fn bg_polls_are_superseded_by_a_later_call_or_a_reply() {
    let (status, s) = ok(
        "bg",
        json!({"action": "status", "task_id": "t1"}),
        "task t1: running",
    );
    let (_, again) = ok(
        "bg",
        json!({"action": "status", "task_id": "t1"}),
        "task t1: done",
    );
    let (list, l) = ok("bg", json!({"action": "list"}), "t1 running");
    let (_, other) = ok(
        "bg",
        json!({"action": "status", "task_id": "t2"}),
        "task t2",
    );
    let m = marks_of(vec![s, again, l, other]);
    assert!(m[&status].starts_with("Superseded"));
    assert!(!m.contains_key(&list), "no later list, no reply yet");

    let (tail, t) = ok("bg", json!({"action": "tail", "task_id": "t9"}), "log");
    let mut parts = vec![t];
    assert!(marks_of(parts.clone()).is_empty());
    parts.extend(replies(1));
    assert!(marks_of(parts)[&tail].starts_with("Old bg poll"));

    let (kill, k) = ok("bg", json!({"action": "kill", "task_id": "t9"}), "killed");
    let mut parts = vec![k];
    parts.extend(replies(3));
    assert!(!marks_of(parts).contains_key(&kill));
}

#[test]
fn a_resolved_error_is_marked_by_a_later_success_or_two_replies() {
    let err = big(400);
    let (failed, f) = call_msgs("bash", json!({"command": "cargo build"}), &err, true);
    let (_, retry) = ok("bash", json!({"command": " cargo build "}), "Finished");
    let m = marks_of(vec![f, retry]);
    assert!(m[&failed].starts_with("Resolved"), "{m:?}");

    let (failed, f) = call_msgs("edit", json!({"path": "a.rs"}), &err, true);
    let (_, fix) = ok("edit", json!({"path": "./a.rs"}), "ok");
    assert!(marks_of(vec![f, fix])[&failed].starts_with("Resolved"));

    let (failed, f) = call_msgs("bash", json!({"command": "make"}), &err, true);
    let mut parts = vec![f];
    parts.extend(replies(1));
    assert!(
        marks_of(parts.clone()).is_empty(),
        "one reply is not enough"
    );
    parts.extend(replies(1));
    assert!(marks_of(parts)[&failed].starts_with("Resolved"));

    let (_, short) = call_msgs("bash", json!({"command": "make"}), "boom", true);
    let mut parts = vec![short];
    parts.extend(replies(4));
    assert!(marks_of(parts).is_empty(), "short errors are cheap to keep");

    let (_, other) = ok("bash", json!({"command": "ls"}), "fine");
    let (unrelated, f) = call_msgs("bash", json!({"command": "make"}), &err, true);
    assert!(!marks_of(vec![f, other]).contains_key(&unrelated));
}

#[test]
fn old_bash_output_waits_for_two_replies_and_a_test_log_for_one() {
    let (old, b) = ok("bash", json!({"command": "git log"}), &big(1300));
    let mut parts = vec![b];
    parts.extend(replies(1));
    assert!(marks_of(parts.clone()).is_empty());
    parts.extend(replies(1));
    assert!(marks_of(parts)[&old].starts_with("Old command output"));

    let log = format!(
        "{}\ntest result: ok. 9 passed; 0 failed",
        "ok line\n".repeat(150)
    );
    let (passing, p) = ok("bash", json!({"command": "cargo test"}), &log);
    let mut parts = vec![p];
    assert!(marks_of(parts.clone()).is_empty());
    parts.extend(replies(1));
    assert!(marks_of(parts)[&passing].starts_with("Passing test log"));

    let (small, s) = ok("bash", json!({"command": "git status"}), &big(500));
    let mut parts = vec![s];
    parts.extend(replies(5));
    assert!(!marks_of(parts).contains_key(&small));
}

#[test]
fn old_fetches_mcp_and_batch_outputs_are_marked_after_two_replies() {
    for tool in ["webfetch", "websearch", "mcp__fs__list", "batch"] {
        let (old, c) = ok(tool, json!({"url": "https://x"}), &big(1300));
        let mut parts = vec![c];
        parts.extend(replies(1));
        assert!(marks_of(parts.clone()).is_empty(), "{tool}");
        parts.extend(replies(1));
        assert!(
            marks_of(parts)[&old].starts_with("Old tool output"),
            "{tool}"
        );
    }
}

#[test]
fn verbose_edit_snippets_age_out_or_are_replaced_by_a_later_edit() {
    let (first, a) = ok("edit", json!({"path": "a.rs"}), "Edited a.rs");
    let (_, b) = ok(
        "multi_edit",
        json!({"files": [{"path": "a.rs"}]}),
        "Edited a.rs",
    );
    let m = marks_of(vec![a, b]);
    assert!(m[&first].starts_with("Old edit snippet"));

    let (big_edit, e) = ok("edit", json!({"path": "z.rs"}), &big(700));
    let mut parts = vec![e];
    parts.extend(replies(2));
    assert!(marks_of(parts.clone()).is_empty());
    parts.extend(replies(1));
    assert!(marks_of(parts)[&big_edit].starts_with("Old edit snippet"));
}

#[test]
fn recent_pinned_and_stubbed_results_stay_unmarked() {
    // Nothing follows: no rule has anything to say.
    let (_, r) = ok("read", json!({"path": "a.rs"}), &big(2000));
    let (_, b) = ok("bash", json!({"command": "git log"}), &big(2000));
    assert!(marks_of(vec![r, b]).is_empty());

    // Pinned tools never go, however old.
    let (_, plan) = ok("plan", json!({"action": "get"}), &big(2000));
    let (_, ask) = ok("ask_question", json!({}), &big(2000));
    let mut parts = vec![plan, ask];
    parts.extend(replies(5));
    assert!(marks_of(parts).is_empty());

    // A stub is already cut.
    let stub = format!("{STUB_PREFIX}read a.rs]");
    let (_, s) = ok("read", json!({"path": "a.rs"}), &stub);
    let (_, again) = ok("read", json!({"path": "a.rs"}), "A");
    let (_, e) = call_msgs(
        "bash",
        json!({"command": "x"}),
        &format!("{stub}{}", big(400)),
        true,
    );
    let mut parts = vec![s, again, e];
    parts.extend(replies(5));
    assert!(marks_of(parts).is_empty());
}

#[test]
fn a_call_without_a_result_is_never_marked() {
    let id = CallId::generate();
    let dangling = vec![Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolUse {
            id,
            name: "bash".into(),
            input: json!({"command": "x"}),
        }],
    )];
    let mut parts = vec![dangling];
    parts.extend(replies(3));
    assert!(marks_of(parts).is_empty());
}

fn tool_steps(n: usize) -> Vec<Vec<Message>> {
    (0..n)
        .map(|i| ok("ls", json!({"path": format!("dir_{i}")}), "ok").1)
        .collect()
}

#[test]
fn step_only_tool_loops_mark_stale_outputs_without_prose_replies() {
    // Search: >= 800 chars after 6 steps (not 5).
    let (search, s) = ok("grep", json!({"pattern": "needle"}), &big(900));
    let mut parts = vec![s];
    parts.extend(tool_steps(5));
    assert!(!marks_of(parts.clone()).contains_key(&search));
    parts.extend(tool_steps(1));
    assert!(marks_of(parts)[&search].starts_with("Old search"));

    // Bash / fetch / batch / mcp: >= 1200 chars after 5 steps (not 4).
    for tool in ["bash", "webfetch", "websearch", "batch", "mcp__x__y"] {
        let (old, b) = ok(tool, json!({"command": "echo"}), &big(1_300));
        let mut parts = vec![b];
        parts.extend(tool_steps(4));
        assert!(!marks_of(parts.clone()).contains_key(&old), "{tool}");
        parts.extend(tool_steps(1));
        assert!(marks_of(parts).contains_key(&old), "{tool}");
    }

    // Edit: >= 600 chars after 6 steps.
    let (edit, e) = ok("edit", json!({"path": "x.rs"}), &big(700));
    let mut parts = vec![e];
    parts.extend(tool_steps(5));
    assert!(!marks_of(parts.clone()).contains_key(&edit));
    parts.extend(tool_steps(1));
    assert!(marks_of(parts)[&edit].starts_with("Old edit snippet"));

    // Passing test log: after 3 steps.
    let log = format!(
        "{}\ntest result: ok. 9 passed; 0 failed",
        "ok line\n".repeat(150)
    );
    let (passing, p) = ok("bash", json!({"command": "cargo test"}), &log);
    let mut parts = vec![p];
    parts.extend(tool_steps(2));
    assert!(!marks_of(parts.clone()).contains_key(&passing));
    parts.extend(tool_steps(1));
    assert!(marks_of(parts)[&passing].starts_with("Passing test log"));

    // Resolved error: after 4 steps.
    let (failed, f) = call_msgs("bash", json!({"command": "make"}), &big(400), true);
    let mut parts = vec![f];
    parts.extend(tool_steps(3));
    assert!(!marks_of(parts.clone()).contains_key(&failed));
    parts.extend(tool_steps(1));
    assert!(marks_of(parts)[&failed].starts_with("Resolved"));

    // Large read: >= 2000 chars after 10 steps (not 9).
    let (read, r) = ok("read", json!({"path": "big.rs"}), &big(2_100));
    let mut parts = vec![r];
    parts.extend(tool_steps(9));
    assert!(!marks_of(parts.clone()).contains_key(&read));
    parts.extend(tool_steps(1));
    assert!(marks_of(parts)[&read].starts_with("Old read output"));

    // Agent tool result: >= 1500 chars after 6 steps or 2 replies.
    let (agent, a) = ok("agent", json!({"prompt": "go"}), &big(1_600));
    let mut step_parts = vec![a.clone()];
    step_parts.extend(tool_steps(5));
    assert!(!marks_of(step_parts.clone()).contains_key(&agent));
    step_parts.extend(tool_steps(1));
    assert!(marks_of(step_parts)[&agent].starts_with("Old subagent result"));

    let mut reply_parts = vec![a];
    reply_parts.extend(replies(1));
    assert!(!marks_of(reply_parts.clone()).contains_key(&agent));
    reply_parts.extend(replies(1));
    assert!(marks_of(reply_parts)[&agent].starts_with("Old subagent result"));
}

#[test]
fn injected_finished_reports_mark_stub_preserve_tags_and_are_idempotent() {
    let task_msg = Message::user(format!(
        "<task_finished id=\"tsk_9\" label=\"cargo test\" exit=\"0\" duration=\"1m02s\">\n{}\n</task_finished>\n\n<notice>keep me</notice>",
        "output line\n".repeat(150)
    ))
    .with_kind(MessageKind::Injected)
    .hidden();
    let agent_msg = Message::user(format!(
        "<agent_finished id=\"agt_3\" name=\"worker\">\n{}\n</agent_finished>",
        "detail line\n".repeat(150)
    ))
    .with_kind(MessageKind::Injected)
    .hidden();
    let notice_only = Message::user(format!("<notice>{}</notice>", "n".repeat(1_500)))
        .with_kind(MessageKind::Injected)
        .hidden();

    let mut msgs = vec![task_msg.clone(), agent_msg.clone(), notice_only];
    msgs.extend(tool_steps(5).into_iter().flatten());
    assert!(
        marked_injected(&rows(msgs.clone())).is_empty(),
        "5 steps not enough"
    );
    msgs.extend(tool_steps(1).into_iter().flatten());
    let marked = marked_injected(&rows(msgs));
    assert!(marked.contains_key(&0));
    assert!(marked.contains_key(&1));
    assert!(
        !marked.contains_key(&2),
        "notice-only injections stay intact"
    );

    let stub = stub_injected_message(&task_msg).expect("stubbed task");
    assert_eq!(stub.role, Role::User);
    assert_eq!(stub.meta.kind, MessageKind::Injected);
    let text = stub.text();
    assert!(text.contains(
        "<task_finished id=\"tsk_9\" label=\"cargo test\" exit=\"0\" duration=\"1m02s\">"
    ));
    assert!(text.contains("chars omitted)"));
    assert!(text.contains("<notice>keep me</notice>"));
    assert!(has_pruned_injected_report(&text));
    assert!(stub_injected_message(&stub).is_none(), "never double-prune");

    let agent_stub = stub_injected_message(&agent_msg).expect("stubbed agent");
    assert!(
        agent_stub
            .text()
            .contains("<agent_finished id=\"agt_3\" name=\"worker\">")
    );
    assert!(agent_stub.text().contains("chars omitted)"));
    assert!(stub_injected_message(&agent_stub).is_none());
}
