//! The in-process fast path of `bash`: a pure pipeline of text utilities (`wc -l f | sort
//! -n`) runs on `pled-harness-coreutils` with no fork, no shell and the same output shape.
//! (It also served a separate `util` tool, now folded into `bash`: the model gets the speed
//! without a second tool to choose; a call to `util` still runs, through `bash`, see
//! [`super::legacy`].)

use std::path::Path;

use pled_harness_coreutils::is_read_only_invocation;
use pled_harness_coreutils::pipeline::{self, PipelineOutput};

#[cfg(test)]
#[path = "in_process_tests.rs"]
mod in_process_tests;

/// Stdout followed by stderr (newline-separated).
fn body(out: &PipelineOutput) -> String {
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.stderr.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&out.stderr);
    }
    text
}

fn push_exit_line(text: &mut String, code: i32) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("[exit code {code}]"));
}

fn preview_of(text: &str) -> String {
    text.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .chars()
        .take(120)
        .collect()
}

/// The utilities `bash` may run in-process: pure text filters whose output matches the real
/// tools on the inputs they accept. File-changing, listing (`ls`, `find`) and shell-builtin
/// utilities always reach the real shell, so `bash` behaves like the user's shell.
const BASH_FAST_PATH: &[&str] = &[
    "wc",
    "head",
    "tail",
    "sort",
    "uniq",
    "cut",
    "tr",
    "nl",
    "tac",
    "rev",
    "paste",
    "join",
    "basename",
    "dirname",
    "realpath",
    "stat",
    "du",
    "tree",
    "diff",
    "jq",
    "sha256sum",
    "md5sum",
    "base64",
    "xxd",
    "sed",
];

/// For `bash`: run `command` in-process when it is a pure pipeline of supported utilities
/// (no redirection, globs, subshells or expansion) that succeeds. Returns `None` when the
/// command must go to a real shell, including whenever the in-process run reported any
/// failure other than `diff` finding differences. This includes an incomplete intermediate
/// stream; truncating the final answer for display does not require a second run.
pub(crate) async fn try_in_process(command: &str, cwd: &Path) -> Option<PipelineOutput> {
    let stages = pipeline::parse(command, cwd, false).ok()?;
    if !stages.iter().all(|s| {
        BASH_FAST_PATH.contains(&s.name.as_str()) && is_read_only_invocation(&s.name, &s.args)
    }) {
        return None;
    }
    let cwd = cwd.to_path_buf();
    let out = tokio::task::spawn_blocking(move || pipeline::run_pipeline(&stages, None, &cwd))
        .await
        .ok()?;
    if out.is_benign() { Some(out) } else { None }
}

/// Model-facing text of an in-process `bash` result: same shape as a spawned one (capped
/// output, then `[exit code N]`), plus a one-line preview.
pub(crate) fn render_for_bash(out: &PipelineOutput) -> (String, String) {
    let text = body(out);
    let preview = preview_of(&text);
    let mut content = text;
    push_exit_line(&mut content, out.code);
    (content, preview)
}
