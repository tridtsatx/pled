//! Prune marks: which tool results the history no longer needs, by plain rules (no
//! model call). They are guesses and shown as such. The rules live in [`rules`]:
//! superseded reads and searches, resolved errors, status polls a later call
//! replaced, and old output the replies have already used.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use pled_harness_types::{CallId, ContentBlock, Message, MessageKind, Role};
use serde_json::Value;

use crate::compaction::{PINNED_TOOLS, STUB_PREFIX, history_call};

#[cfg(test)]
#[path = "marks_tests.rs"]
mod marks_tests;
#[path = "marks_rules.rs"]
mod rules;

/// A passing test log shorter than this (chars) costs less to keep than to explain.
const TEST_LOG_MIN_CHARS: usize = 1_000;
/// A search that found more files than this is never called superseded.
const SEARCH_MAX_FILES: usize = 8;
const TEST_COMMANDS: &[&str] = &[
    "cargo test",
    "cargo nextest",
    "pytest",
    "go test",
    "npm test",
    "npm run test",
    "yarn test",
    "pnpm test",
    "jest",
    "vitest",
    "gradle test",
    "gradlew test",
    "mvn test",
    "dotnet test",
    "ctest",
    "make test",
];
const PASS_MARKERS: &[&str] = &[
    "test result: ok",
    " passed",
    "0 failed",
    "all tests passed",
    "ok  \t",
];
const FAIL_MARKERS: &[&str] = &[
    "FAILED",
    "panicked",
    "error[",
    "error:",
    "Traceback",
    "✗",
    "FAIL ",
];

/// One tool call with its result, in call order.
pub(crate) struct Call<'a> {
    pub id: &'a CallId,
    pub name: &'a str,
    pub input: Cow<'a, Value>,
    pub result: Option<Done<'a>>,
}

pub(crate) struct Done<'a> {
    pub text: &'a str,
    pub is_error: bool,
    full_reads: &'a [String],
    /// Index of the message holding the `ToolResult`.
    pub row: usize,
}

pub(crate) fn collect(rows: &[(u64, Arc<Message>)]) -> Vec<Call<'_>> {
    let mut calls: Vec<Call<'_>> = Vec::new();
    let mut by_id: HashMap<&CallId, usize> = HashMap::new();
    for (row, (_, msg)) in rows.iter().enumerate() {
        for block in &msg.content {
            match block {
                ContentBlock::ToolUse { id, name, input } => {
                    let (name, input) = history_call(name, input);
                    by_id.insert(id, calls.len());
                    calls.push(Call {
                        id,
                        name,
                        input,
                        result: None,
                    });
                }
                ContentBlock::ToolResult {
                    call_id,
                    content,
                    is_error,
                } => {
                    if let Some(&at) = by_id.get(call_id) {
                        calls[at].result = Some(Done {
                            text: content,
                            is_error: *is_error,
                            full_reads: &msg.meta.full_reads,
                            row,
                        });
                    }
                }
                ContentBlock::Text { .. }
                | ContentBlock::Reasoning { .. }
                | ContentBlock::Image { .. } => {}
            }
        }
    }
    calls
}

/// Compare complete keys, never basenames or arbitrary path suffixes.
fn same_path(a: &str, b: &str) -> bool {
    fn normalized(path: &str) -> &Path {
        let path = Path::new(path);
        path.strip_prefix(".").unwrap_or(path)
    }
    let a = pled_harness_types::path_key(a, cfg!(windows));
    let b = pled_harness_types::path_key(b, cfg!(windows));
    normalized(&a) == normalized(&b)
}

fn fully_delivered(call: &Call<'_>, file: &str) -> bool {
    call.result.as_ref().is_some_and(|r| {
        !r.is_error
            && !r.text.starts_with(STUB_PREFIX)
            && r.full_reads.iter().any(|key| same_path(key, file))
    })
}

/// Blank lines and the lines a result carries around its rows: the context counter
/// (`[pled #c3] ctx ...`) and the footers (`— N more ...`, `[... omitted ...]`).
fn is_noise_line(line: &str) -> bool {
    let line = line.trim();
    line.is_empty()
        || line.starts_with("[pled #c")
        || line.starts_with("— ")
        || line.starts_with("[... ")
}

/// Files a `grep` (`path:line:text`) or `glob` (one path per line) result names.
fn found_files(name: &str, text: &str) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for line in text.lines().filter(|l| !is_noise_line(l)) {
        let file = match name {
            "grep" => match line.split_once(':') {
                Some((file, rest)) if rest.starts_with(|c: char| c.is_ascii_digit()) => file,
                _ => continue,
            },
            _ => line.trim(),
        };
        if !files.iter().any(|f| f == file) {
            files.push(file.to_string());
            if files.len() > SEARCH_MAX_FILES {
                break;
            }
        }
    }
    files
}

fn is_passing_test_log(call: &Call<'_>, done: &Done<'_>) -> bool {
    let Some(command) = call.input.get("command").and_then(Value::as_str) else {
        return false;
    };
    !done.is_error
        && done.text.chars().count() >= TEST_LOG_MIN_CHARS
        && TEST_COMMANDS.iter().any(|t| command.contains(t))
        && PASS_MARKERS.iter().any(|m| done.text.contains(m))
        && !FAIL_MARKERS.iter().any(|m| done.text.contains(m))
}

/// A search every one of whose (few) found files was read in full afterwards.
fn files_read_in_full(call: &Call<'_>, done: &Done<'_>, later: &[Call<'_>]) -> bool {
    let files = found_files(call.name, done.text);
    !files.is_empty()
        && files.len() <= SEARCH_MAX_FILES
        && files.iter().all(|file| {
            // Glob prints paths relative to its root; grep uses the cwd.
            let rooted;
            let file = if call.name == "glob"
                && let Some(root) = rules::paths_of(&call.input).first()
            {
                rooted = Path::new(root).join(file);
                let Some(path) = rooted.to_str() else {
                    return false;
                };
                path
            } else {
                file
            };
            later.iter().any(|c| fully_delivered(c, file))
        })
}

/// Minimum characters for a `<task_finished`/`<agent_finished` injection to be prunable.
pub(crate) const INJECTED_MIN_CHARS: usize = 1_200;
const INJECTED_REPLIES: usize = 2;
const INJECTED_STEPS: usize = 6;
const INJECTED_TAGS: &[(&str, &str)] = &[
    ("<agent_finished", "</agent_finished>"),
    ("<task_finished", "</task_finished>"),
];

/// Rows of assistant messages that invoked tools (each one is one tool-call step).
fn tool_step_rows(messages: impl Iterator<Item = impl AsRef<Message>>) -> Vec<usize> {
    messages
        .enumerate()
        .filter(|(_, m)| {
            let m = m.as_ref();
            m.role == Role::Assistant
                && m.content
                    .iter()
                    .any(|b| matches!(b, ContentBlock::ToolUse { .. }))
        })
        .map(|(row, _)| row)
        .collect()
}

/// Rows of the assistant's replies with text, in order.
fn reply_rows(messages: impl Iterator<Item = impl AsRef<Message>>) -> Vec<usize> {
    messages
        .enumerate()
        .filter(|(_, m)| {
            let m = m.as_ref();
            m.role == Role::Assistant
                && m.content
                    .iter()
                    .any(|b| matches!(b, ContentBlock::Text { text } if !text.trim().is_empty()))
        })
        .map(|(row, _)| row)
        .collect()
}

/// The marked results: call id → why. Pinned tools and stubs are never marked.
pub(crate) fn marked(rows: &[(u64, Arc<Message>)], calls: &[Call<'_>]) -> HashMap<CallId, String> {
    let replies = reply_rows(rows.iter().map(|(_, m)| m));
    let steps = tool_step_rows(rows.iter().map(|(_, m)| m));
    let actions = rules::actions(calls);
    let mut out = HashMap::new();
    for (i, call) in calls.iter().enumerate() {
        let Some(done) = &call.result else { continue };
        if done.text.starts_with(STUB_PREFIX) || PINNED_TOOLS.contains(&call.name) {
            continue;
        }
        let after = rules::After {
            calls: &calls[i + 1..],
            actions: &actions[i + 1..],
            replies: replies.len() - replies.partition_point(|&row| row <= done.row),
            steps: steps.len() - steps.partition_point(|&row| row <= done.row),
        };
        let reason = if done.is_error {
            rules::resolved_error(call, done, &after)
        } else {
            rules::superseded(call, done, &after)
        };
        if let Some(reason) = reason {
            out.insert(call.id.clone(), reason);
        }
    }
    out
}

fn is_stubbed_injected_body(body: &str) -> bool {
    let Some(digits) = body
        .trim()
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix("chars omitted)"))
        .map(str::trim)
    else {
        return false;
    };
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

fn next_injected_open(text: &str, from: usize) -> Option<(usize, &'static str, &'static str)> {
    INJECTED_TAGS
        .iter()
        .filter_map(|&(open, close)| {
            let mut search = from;
            while let Some(rel) = text[search..].find(open) {
                let start = search + rel;
                let after = text.get(start + open.len()..)?.chars().next()?;
                if after.is_ascii_whitespace() || after == '>' {
                    return Some((start, open, close));
                }
                search = start + open.len();
            }
            None
        })
        .min_by_key(|(start, _, _)| *start)
}

/// Whether `text` already contains a pruned `<agent_finished>`/`<task_finished>` stub.
pub(crate) fn has_pruned_injected_report(text: &str) -> bool {
    let mut cursor = 0usize;
    while let Some((start, _, close)) = next_injected_open(text, cursor) {
        let Some(open_end_rel) = text[start..].find('>') else {
            break;
        };
        let open_end = start + open_end_rel;
        if text[start..open_end].ends_with('/') {
            cursor = open_end + 1;
            continue;
        }
        let body_start = open_end + 1;
        let Some(close_rel) = text[body_start..].find(close) else {
            break;
        };
        let close_start = body_start + close_rel;
        if is_stubbed_injected_body(&text[body_start..close_start]) {
            return true;
        }
        cursor = close_start + close.len();
    }
    false
}

/// Replace bulky bodies of `<agent_finished ...>...</agent_finished>` and
/// `<task_finished ...>...</task_finished>` blocks with `(N chars omitted)`, preserving
/// opening tags (`id`, `name`, `label`, `status`, `exit`, `duration`) and leaving all
/// other tags untouched. Returns `None` when nothing changed or the stub would not shrink
/// estimated tokens.
pub(crate) fn stub_injected_reports(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len().min(512));
    let mut cursor = 0usize;
    let mut changed = false;
    while cursor < text.len() {
        let Some((start, _, close)) = next_injected_open(text, cursor) else {
            out.push_str(&text[cursor..]);
            break;
        };
        out.push_str(&text[cursor..start]);
        let Some(open_end_rel) = text[start..].find('>') else {
            out.push_str(&text[start..]);
            break;
        };
        let open_end = start + open_end_rel;
        if text[start..open_end].ends_with('/') {
            out.push_str(&text[start..=open_end]);
            cursor = open_end + 1;
            continue;
        }
        let body_start = open_end + 1;
        let Some(close_rel) = text[body_start..].find(close) else {
            out.push_str(&text[start..]);
            break;
        };
        let close_start = body_start + close_rel;
        let body = &text[body_start..close_start];
        let close_end = close_start + close.len();
        if is_stubbed_injected_body(body) || body.trim().is_empty() {
            out.push_str(&text[start..close_end]);
        } else {
            let omitted = body.trim().chars().count();
            let replacement = format!("\n({omitted} chars omitted)\n");
            if replacement.len() < body.len() {
                out.push_str(&text[start..=open_end]);
                out.push_str(&replacement);
                out.push_str(close);
                changed = true;
            } else {
                out.push_str(&text[start..close_end]);
            }
        }
        cursor = close_end;
    }
    if !changed {
        return None;
    }
    (pled_harness_types::estimate_tokens(&out) < pled_harness_types::estimate_tokens(text))
        .then_some(out)
}

/// Return a cloned message with bulky `<agent_finished`/`<task_finished` blocks stubbed,
/// preserving role, metadata, message count, and any non-text blocks.
pub(crate) fn stub_injected_message(msg: &Message) -> Option<Message> {
    if msg.role != Role::User || msg.meta.kind != MessageKind::Injected {
        return None;
    }
    let mut changed = false;
    let content: Vec<ContentBlock> = msg
        .content
        .iter()
        .map(|block| match block {
            ContentBlock::Text { text } => match stub_injected_reports(text) {
                Some(stub) => {
                    changed = true;
                    ContentBlock::Text { text: stub }
                }
                None => block.clone(),
            },
            ContentBlock::Reasoning { .. }
            | ContentBlock::ToolUse { .. }
            | ContentBlock::ToolResult { .. }
            | ContentBlock::Image { .. } => block.clone(),
        })
        .collect();
    if !changed {
        return None;
    }
    let mut next = msg.clone();
    next.content = content;
    Some(next)
}

fn stale_injected_indices(messages: &[Arc<Message>]) -> HashMap<usize, String> {
    let replies = reply_rows(messages.iter());
    let steps = tool_step_rows(messages.iter());
    let mut out = HashMap::new();
    for (i, msg) in messages.iter().enumerate() {
        if msg.role != Role::User || msg.meta.kind != MessageKind::Injected {
            continue;
        }
        let text = msg.text();
        if text.chars().count() < INJECTED_MIN_CHARS {
            continue;
        }
        let replies_after = replies.len() - replies.partition_point(|&row| row <= i);
        let steps_after = steps.len() - steps.partition_point(|&row| row <= i);
        if replies_after < INJECTED_REPLIES && steps_after < INJECTED_STEPS {
            continue;
        }
        if stub_injected_reports(&text).is_some() {
            out.insert(
                i,
                "Old finished report: later replies or steps have used it".to_string(),
            );
        }
    }
    out
}

/// Indices of stale `<agent_finished`/`<task_finished` injected messages in `messages`.
pub(crate) fn marked_injected_messages(messages: &[Arc<Message>]) -> HashMap<usize, String> {
    stale_injected_indices(messages)
}

/// Message seqs of stale `<agent_finished`/`<task_finished` injected messages in `rows`.
pub(crate) fn marked_injected(rows: &[(u64, Arc<Message>)]) -> HashMap<u64, String> {
    let messages: Vec<Arc<Message>> = rows.iter().map(|(_, m)| m.clone()).collect();
    stale_injected_indices(&messages)
        .into_iter()
        .map(|(i, reason)| (rows[i].0, reason))
        .collect()
}
