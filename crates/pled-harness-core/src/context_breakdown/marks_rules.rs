//! The rules behind prune marks: for one finished call, whether a later call or the
//! replies since have made its result dead weight. Pure; every figure is a count of
//! later calls, later replies or characters.

use std::path::PathBuf;

use serde_json::Value;

use super::{Call, Done, files_read_in_full, is_passing_test_log};

/// Output of a search/listing this long is old news once enough replies or steps followed.
const OLD_SEARCH_MIN_CHARS: usize = 800;
const OLD_SEARCH_REPLIES: usize = 3;
const OLD_SEARCH_STEPS: usize = 6;
/// Output of a shell command, fetch, batch or MCP call this long is old news once stale.
const OLD_OUTPUT_MIN_CHARS: usize = 1_200;
const OLD_OUTPUT_REPLIES: usize = 2;
const OLD_OUTPUT_STEPS: usize = 5;
/// An edit's echoed snippet this long is old news after three replies or six steps.
const OLD_EDIT_MIN_CHARS: usize = 600;
const OLD_EDIT_REPLIES: usize = 3;
const OLD_EDIT_STEPS: usize = 6;
/// A large read this long is old news after four replies or ten steps.
const OLD_READ_MIN_CHARS: usize = 2_000;
const OLD_READ_REPLIES: usize = 4;
const OLD_READ_STEPS: usize = 10;
/// A subagent tool result this long is old news after two replies or six steps.
const OLD_AGENT_MIN_CHARS: usize = 1_500;
const OLD_AGENT_REPLIES: usize = 2;
const OLD_AGENT_STEPS: usize = 6;
/// A passing test log goes after one reply or three tool steps.
const TEST_LOG_REPLIES: usize = 1;
const TEST_LOG_STEPS: usize = 3;
/// An error shorter than this costs less to keep than to explain.
const ERROR_MIN_CHARS: usize = 300;
const ERROR_REPLIES: usize = 2;
const ERROR_STEPS: usize = 4;

/// What a successful call did to which files: the call itself, or each op of a batch.
pub(super) struct Action {
    name: String,
    keys: Vec<PathBuf>,
    /// A read of part of a file (range, symbol, pages, outline).
    ranged: bool,
}

/// What follows the call being judged.
pub(super) struct After<'c, 'a> {
    pub calls: &'c [Call<'a>],
    /// [`actions`] of `calls`, same order.
    pub actions: &'c [Vec<Action>],
    /// Assistant messages with text after the call's result.
    pub replies: usize,
    /// Subsequent tool-call steps (assistant messages with `ToolUse`) after the call's result.
    pub steps: usize,
}

/// Paths a call input names: `path`, `file_path` and a `files` array (strings or
/// objects with a `path`).
pub(super) fn paths_of(input: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(path) = ["path", "file_path"]
        .iter()
        .find_map(|key| input.get(*key).and_then(Value::as_str))
    {
        out.push(path.to_string());
    }
    if let Some(files) = input.get("files").and_then(Value::as_array) {
        for file in files {
            let path = file.as_str().or_else(|| {
                ["path", "file_path"]
                    .iter()
                    .find_map(|key| file.get(*key).and_then(Value::as_str))
            });
            if let Some(path) = path {
                out.push(path.to_string());
            }
        }
    }
    out
}

fn path_keys(input: &Value) -> Vec<PathBuf> {
    paths_of(input)
        .iter()
        .map(|path| {
            let key = pled_harness_types::path_key(path, cfg!(windows));
            let path = std::path::Path::new(&*key);
            path.strip_prefix(".").unwrap_or(path).to_path_buf()
        })
        .collect()
}

fn is_ranged(input: &Value) -> bool {
    let set = |key: &str| input.get(key).is_some_and(|v| !v.is_null());
    set("offset")
        || set("limit")
        || set("symbol")
        || set("pages")
        || input
            .get("expand")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
        || input.get("mode").and_then(Value::as_str) == Some("outline")
}

fn action(name: &str, input: &Value) -> Action {
    Action {
        name: name.to_string(),
        keys: path_keys(input),
        ranged: name == "read" && is_ranged(input),
    }
}

/// The actions of every call that succeeded (none for a call without a result or with
/// an error), one list per call.
pub(super) fn actions(calls: &[Call<'_>]) -> Vec<Vec<Action>> {
    calls
        .iter()
        .map(|call| {
            if !succeeded(call) {
                return Vec::new();
            }
            if call.name == "batch" {
                let ops = call.input.get("ops").and_then(Value::as_array);
                return ops
                    .into_iter()
                    .flatten()
                    .filter_map(|op| {
                        let name = ["tool", "name"]
                            .iter()
                            .find_map(|key| op.get(*key).and_then(Value::as_str))?;
                        let input = op.get("input").unwrap_or(&Value::Null);
                        Some(action(name, input))
                    })
                    .collect();
            }
            vec![action(call.name, &call.input)]
        })
        .collect()
}

fn succeeded(call: &Call<'_>) -> bool {
    call.result.as_ref().is_some_and(|r| !r.is_error)
}

fn overlaps(a: &[PathBuf], b: &[PathBuf]) -> bool {
    a.iter().any(|k| b.contains(k))
}

fn is_edit(name: &str) -> bool {
    matches!(name, "edit" | "multi_edit" | "write")
}

impl After<'_, '_> {
    fn any_action(&self, pred: impl Fn(&Action) -> bool) -> bool {
        self.actions.iter().flatten().any(pred)
    }

    fn repeated(&self, call: &Call<'_>) -> bool {
        self.calls
            .iter()
            .any(|c| c.name == call.name && *c.input == *call.input && succeeded(c))
    }
}

/// Why a successful call's result is no longer needed, if it is not.
pub(super) fn superseded(
    call: &Call<'_>,
    done: &Done<'_>,
    after: &After<'_, '_>,
) -> Option<String> {
    let len = done.text.chars().count();
    let old = |min: usize, replies: usize, steps: usize| {
        len >= min && (after.replies >= replies || after.steps >= steps)
    };
    let reason = match call.name {
        "read" => stale_read(
            call,
            after,
            old(OLD_READ_MIN_CHARS, OLD_READ_REPLIES, OLD_READ_STEPS),
        ),
        "grep" | "glob" | "ls" | "symbols" => {
            if matches!(call.name, "grep" | "glob") && files_read_in_full(call, done, after.calls) {
                Some("Superseded: every file it found was read in full afterwards")
            } else if after.repeated(call) {
                Some("Superseded: the same search ran again afterwards")
            } else if old(OLD_SEARCH_MIN_CHARS, OLD_SEARCH_REPLIES, OLD_SEARCH_STEPS) {
                Some("Old search output: later replies or steps have used it")
            } else {
                None
            }
        }
        "bg" => stale_bg(call, after),
        "bash" => {
            if is_passing_test_log(call, done)
                && (after.replies >= TEST_LOG_REPLIES || after.steps >= TEST_LOG_STEPS)
            {
                Some("Passing test log: the verdict is already behind us")
            } else if old(OLD_OUTPUT_MIN_CHARS, OLD_OUTPUT_REPLIES, OLD_OUTPUT_STEPS) {
                Some("Old command output: later replies or steps have used it")
            } else {
                None
            }
        }
        "webfetch" | "websearch" | "WebSearch" | "search_web" | "web_search" | "batch" => {
            old(OLD_OUTPUT_MIN_CHARS, OLD_OUTPUT_REPLIES, OLD_OUTPUT_STEPS)
                .then_some("Old tool output: later replies or steps have used it")
        }
        name if name.starts_with("mcp__") => {
            old(OLD_OUTPUT_MIN_CHARS, OLD_OUTPUT_REPLIES, OLD_OUTPUT_STEPS)
                .then_some("Old tool output: later replies or steps have used it")
        }
        "edit" | "multi_edit" => stale_edit(
            call,
            after,
            old(OLD_EDIT_MIN_CHARS, OLD_EDIT_REPLIES, OLD_EDIT_STEPS),
        ),
        "agent" => old(OLD_AGENT_MIN_CHARS, OLD_AGENT_REPLIES, OLD_AGENT_STEPS)
            .then_some("Old subagent result: later replies or steps have used it"),
        _ => None,
    };
    reason.map(str::to_string)
}

fn stale_read(call: &Call<'_>, after: &After<'_, '_>, old: bool) -> Option<&'static str> {
    let keys = path_keys(&call.input);
    if !keys.is_empty() {
        if after.any_action(|a| is_edit(&a.name) && overlaps(&a.keys, &keys)) {
            return Some("Stale: the file was edited afterwards");
        }
        if after.any_action(|a| a.name == "read" && !a.ranged && overlaps(&a.keys, &keys)) {
            return Some("Superseded: the file was read again afterwards");
        }
    }
    old.then_some("Old read output: large file read several replies or steps ago")
}

fn stale_edit(call: &Call<'_>, after: &After<'_, '_>, old: bool) -> Option<&'static str> {
    let keys = path_keys(&call.input);
    if !keys.is_empty() && after.any_action(|a| is_edit(&a.name) && overlaps(&a.keys, &keys)) {
        return Some("Old edit snippet: the file was edited again afterwards");
    }
    old.then_some("Old edit snippet: applied several replies ago")
}

/// A `bg` status/list/tail goes once a later `bg` call covers the same task (or the
/// list), or once the model has replied since.
fn stale_bg(call: &Call<'_>, after: &After<'_, '_>) -> Option<&'static str> {
    let action = call.input.get("action").and_then(Value::as_str)?;
    if !matches!(action, "status" | "list" | "tail") {
        return None;
    }
    let task = call.input.get("task_id").and_then(Value::as_str);
    let covered = after.calls.iter().any(|c| {
        c.name == "bg"
            && succeeded(c)
            && match task {
                Some(task) => c.input.get("task_id").and_then(Value::as_str) == Some(task),
                None => c.input.get("action").and_then(Value::as_str) == Some("list"),
            }
    });
    if covered {
        Some("Superseded: a later bg call covers it")
    } else if after.replies >= 1 {
        Some("Old bg poll: the model has replied since")
    } else {
        None
    }
}

/// An error that a later successful call to the same target fixed, or that later
/// replies have long since answered.
pub(super) fn resolved_error(
    call: &Call<'_>,
    done: &Done<'_>,
    after: &After<'_, '_>,
) -> Option<String> {
    if done.text.chars().count() < ERROR_MIN_CHARS {
        return None;
    }
    let keys = path_keys(&call.input);
    let command = call
        .input
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|c| !c.is_empty());
    let retried = after.calls.iter().any(|c| {
        c.name == call.name
            && succeeded(c)
            && (command.is_some_and(|cmd| {
                c.input
                    .get("command")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    == Some(cmd)
            }) || (!keys.is_empty() && overlaps(&path_keys(&c.input), &keys)))
    });
    if retried {
        Some("Resolved: a later call to the same target succeeded".to_string())
    } else if after.replies >= ERROR_REPLIES || after.steps >= ERROR_STEPS {
        Some("Resolved: later replies or steps already dealt with this error".to_string())
    } else {
        None
    }
}
