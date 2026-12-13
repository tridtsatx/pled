//! `util`: common text utilities run in-process (no shell, no fork).
//!
//! Backed by `pled-harness-coreutils`. The model gives `cmd` as a simple pipeline
//! (`wc -l src/*.rs | sort -n`); quoting follows the shell, globs are expanded, and
//! redirection, `;`, `&`, subshells and variable expansion are refused. The tool is
//! read-only (no utility writes files); paths outside the workspace ask permission.

use std::path::Path;

use async_trait::async_trait;
use pled_harness_coreutils::argscan::path_operands;
use pled_harness_coreutils::is_read_only_invocation;
use pled_harness_coreutils::pipeline::{self, PipelineOutput, Stage};
use pled_harness_sandbox::Access;
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::{is_outside_workspace, parse_input};
use crate::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

#[cfg(test)]
#[path = "utils_tests.rs"]
mod utils_tests;

pub const NAME: &str = "util";

pub struct UtilTool;

#[derive(Deserialize, Default)]
#[serde(default)]
struct UtilInput {
    cmd: String,
}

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

/// Output for the `util` tool: an exit-code line only when something failed.
fn render(out: &PipelineOutput) -> String {
    let mut text = body(out);
    if !out.is_benign() || out.code != 0 {
        let code = out.failure.as_ref().map(|(_, c)| *c).unwrap_or(out.code);
        push_exit_line(&mut text, code);
    }
    text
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

/// Paths named by the pipeline that resolve outside the workspace.
fn outside_paths(stages: &[Stage], cwd: &Path) -> Vec<String> {
    let mut outside = Vec::new();
    for stage in stages {
        for operand in path_operands(&stage.name, &stage.args) {
            let full = if pled_harness_types::is_model_absolute(&operand, cfg!(windows)) {
                Path::new(&operand).to_path_buf()
            } else {
                cwd.join(&operand)
            };
            if is_outside_workspace(&full, cwd) {
                outside.push(operand);
            }
        }
    }
    outside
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

/// Directory walkers that default to the cwd. `grep -r` and `find` include
/// their implicit roots in `path_operands` instead.
const DIR_WALKERS: &[&str] = &["tree", "du", "ls"];

/// Check every file operand of `stages` against the sandbox for reading; the
/// first refused one is the error. Globs are already expanded, so each file a
/// pattern names is judged on its own. A directory walker must not reach a hidden subtree:
/// this process is not confined, so such a walk is refused here.
fn check_operands(stages: &[Stage], ctx: &ToolCtx) -> Result<(), ToolError> {
    let gate = ctx.path_gate();
    for stage in stages {
        let mut operands = path_operands(&stage.name, &stage.args);
        if stage.name == "find"
            && stage.args.iter().any(|arg| arg == "-L")
            && ctx.host.sandbox_policy().is_some_and(|p| p.is_enforced())
        {
            return Err(ToolError::Denied(
                "`find -L` can follow links outside the sandbox; use `bash` instead".into(),
            ));
        }
        let default_root = DIR_WALKERS.contains(&stage.name.as_str());
        if default_root && operands.is_empty() {
            operands.push(".".to_string());
        }
        let walks = default_root || matches!(stage.name.as_str(), "grep" | "find");
        for operand in operands {
            let resolved = gate.check(&ctx.resolve(Path::new(&operand)), Access::Read)?;
            if walks && gate.hides_inside(&resolved) {
                return Err(ToolError::Denied(format!(
                    "`{}` would list {operand}, which holds paths the sandbox hides \
                     (`sandbox.deny_read`); name a narrower directory, or run it through \
                     `bash`, where the sandbox hides them",
                    stage.name
                )));
            }
        }
    }
    Ok(())
}

/// `command`'s stages when every one is a [`BASH_FAST_PATH`] utility.
fn fast_path_stages(command: &str, cwd: &Path) -> Option<Vec<Stage>> {
    let stages = pipeline::parse(command, cwd, false).ok()?;
    stages
        .iter()
        .all(|s| {
            BASH_FAST_PATH.contains(&s.name.as_str()) && is_read_only_invocation(&s.name, &s.args)
        })
        .then_some(stages)
}

/// [`try_in_process`] for a session with a sandbox: a pipeline that names a
/// path the sandbox refuses is not run here (this process is not confined) but
/// left to the real shell, where the OS layer judges it.
pub(crate) async fn try_in_process_checked(command: &str, ctx: &ToolCtx) -> Option<PipelineOutput> {
    let stages = fast_path_stages(command, &ctx.cwd)?;
    check_operands(&stages, ctx).ok()?;
    let cwd = ctx.cwd.clone();
    let out = tokio::task::spawn_blocking(move || pipeline::run_pipeline(&stages, None, &cwd))
        .await
        .ok()?;
    if out.is_benign() { Some(out) } else { None }
}

/// For `bash`: run `command` in-process when it is a pure pipeline of supported utilities
/// (no redirection, globs, subshells or expansion) that succeeds. Returns `None` when the
/// command must go to a real shell, including whenever the in-process run reported any
/// failure other than `diff` finding differences. This includes an incomplete intermediate
/// stream; truncating the final answer for display does not require a second run.
/// Does not consult the sandbox: `bash` uses [`try_in_process_checked`]; this form is
/// the tests' baseline.
#[cfg(test)]
pub(crate) async fn try_in_process(command: &str, cwd: &Path) -> Option<PipelineOutput> {
    let stages = fast_path_stages(command, cwd)?;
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

#[async_trait]
impl Tool for UtilTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        include_str!("../prompts/util.md").trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["cmd"],
            "properties": {
                "cmd": {"type": "string", "description": "Pipeline of supported utilities, e.g. `sort -n a.txt | uniq -c | head -5`."}
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    /// Parse the pipeline (globs expanded against `ctx.cwd`), ask permission when any file
    /// operand lies outside the workspace, run it on a blocking thread, and return the
    /// output (capped) plus stderr and an `[exit code N]` line on failure.
    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<UtilInput>(input)?;
        if args.cmd.trim().is_empty() {
            return Err(ToolError::invalid("cmd cannot be empty"));
        }
        let stages = pipeline::parse(&args.cmd, &ctx.cwd, true)
            .map_err(|e| ToolError::invalid(e.to_string()))?;
        if let Some(stage) = stages
            .iter()
            .find(|s| !is_read_only_invocation(&s.name, &s.args))
        {
            return Err(ToolError::invalid(format!(
                "`{}` is not available in this read-only tool; use bash",
                stage.name
            )));
        }

        check_operands(&stages, ctx)?;
        let outside = outside_paths(&stages, &ctx.cwd);
        if !outside.is_empty() {
            let first_60: String = args.cmd.chars().take(60).collect();
            ctx.require_permission(
                format!("Util: {first_60} (reads outside workspace)"),
                format!(
                    "{}\n\nOutside the workspace: {}",
                    args.cmd,
                    outside.join(", ")
                ),
                None,
            )
            .await?;
        }
        if ctx.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }

        let cwd = ctx.cwd.clone();
        let mut out =
            tokio::task::spawn_blocking(move || pipeline::run_pipeline(&stages, None, &cwd))
                .await
                .map_err(|e| ToolError::failed(e.to_string()))?;

        // Each call starts in the session's directory (a `cd` in `bash` does not carry
        // over): say so when a path was not found.
        if out.stderr.contains("No such file or directory") {
            out.stderr.push_str(&format!(
                "[relative paths resolve from the session directory {}]\n",
                ctx.cwd.display()
            ));
        }
        let text = render(&out);
        let preview = preview_of(&text);
        let content = text;
        let first_60: String = args.cmd.chars().take(60).collect();
        let mut result = ToolOutput::text(content)
            .with_title(format!("Util {first_60}"))
            .with_preview(preview);
        result.is_error = !out.is_benign();
        Ok(result)
    }
}
