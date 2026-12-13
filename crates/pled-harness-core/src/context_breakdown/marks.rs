//! Prune marks: which tool results the history no longer needs, by three plain
//! heuristics (no model call). They are guesses and shown as such:
//!
//! - a file `read` whose file was edited or rewritten later (the model has the edit);
//! - a `grep`/`glob` whose every found file was read in full afterwards;
//! - a long, passing test-run log the model has already answered after.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use pled_harness_types::{CallId, ContentBlock, Message, Role};
use serde_json::Value;

use crate::compaction::{PINNED_TOOLS, STUB_PREFIX, history_call};

/// A passing test log shorter than this (chars) costs less to keep than to explain.
const TEST_LOG_MIN_CHARS: usize = 2_000;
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

fn path_of(input: &Value) -> Option<&str> {
    ["path", "file_path"]
        .iter()
        .find_map(|key| input.get(*key).and_then(Value::as_str))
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

fn is_edit(name: &str) -> bool {
    matches!(name, "edit" | "multi_edit" | "write")
}

fn fully_delivered(call: &Call<'_>, file: &str) -> bool {
    call.result.as_ref().is_some_and(|r| {
        !r.is_error
            && !r.text.starts_with(STUB_PREFIX)
            && r.full_reads.iter().any(|key| same_path(key, file))
    })
}

/// Files a `grep` (`path:line:text`) or `glob` (one path per line) result names.
fn found_files(name: &str, text: &str) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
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

/// The marked results: call id → why. Pinned tools, stubs and failed calls are never marked.
pub(crate) fn marked(rows: &[(u64, Arc<Message>)], calls: &[Call<'_>]) -> HashMap<CallId, String> {
    let last_reply_row = rows
        .iter()
        .rposition(|(_, m)| m.role == Role::Assistant && !m.text().trim().is_empty());
    let mut out = HashMap::new();
    for (i, call) in calls.iter().enumerate() {
        let Some(done) = &call.result else { continue };
        if done.is_error || done.text.starts_with(STUB_PREFIX) || PINNED_TOOLS.contains(&call.name)
        {
            continue;
        }
        let later = &calls[i + 1..];
        let reason = match call.name {
            "read" => path_of(&call.input).and_then(|path| {
                later
                    .iter()
                    .any(|c| {
                        is_edit(c.name)
                            && c.result.as_ref().is_some_and(|r| !r.is_error)
                            && path_of(&c.input).is_some_and(|p| same_path(p, path))
                    })
                    .then_some("Stale: the file was edited afterwards")
            }),
            "grep" | "glob" => {
                let files = found_files(call.name, done.text);
                (!files.is_empty()
                    && files.len() <= SEARCH_MAX_FILES
                    && files.iter().all(|file| {
                        // Glob prints paths relative to its root; grep uses the cwd.
                        let rooted;
                        let file = if call.name == "glob"
                            && let Some(root) = path_of(&call.input)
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
                    }))
                .then_some("Superseded: every file it found was read in full afterwards")
            }
            "bash" => (is_passing_test_log(call, done)
                && last_reply_row.is_some_and(|reply| reply > done.row))
            .then_some("Passing test log: the verdict is already in a reply"),
            _ => None,
        };
        if let Some(reason) = reason {
            out.insert(call.id.clone(), reason.to_string());
        }
    }
    out
}
