//! `bash`: run a shell command as a session task (spec §9).

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use super::bash_compact::compact_shell_output;
use super::helpers::{parse_input, preview_body};
use crate::{
    DefinitionCache, PermissionSubject, Tool, ToolCtx, ToolError, ToolKind, ToolOutput, WaitOutcome,
};

#[path = "bash_mcp.rs"]
mod bash_mcp;
#[cfg(test)]
#[path = "bash_mcp_tests.rs"]
mod bash_mcp_tests;
#[path = "bash_shell.rs"]
mod bash_shell;
#[cfg(test)]
#[path = "bash_tests.rs"]
mod bash_tests;
#[path = "ssh_multiplex.rs"]
mod ssh_multiplex;
#[cfg(test)]
#[path = "ssh_multiplex_tests.rs"]
mod ssh_multiplex_tests;

pub const NAME: &str = "bash";

/// How long a spawn may stay pending before the row shows "waiting for a process slot".
const SLOT_WAIT_NOTICE: Duration = Duration::from_millis(1500);

#[cfg(not(windows))]
const DESCRIPTION: &str = include_str!("../prompts/bash.md");
/// Windows runs commands in the embedded shell (`pled shell-worker`), not Git Bash.
#[cfg(windows)]
const DESCRIPTION: &str = concat!(
    include_str!("../prompts/bash.md"),
    "\n",
    include_str!("../prompts/bash_windows.md"),
);

/// The description of the freehand profile's only work tool: no pointer to `read`,
/// `grep`, `glob` or `bg`, none of which that profile offers.
#[cfg(not(windows))]
const FREEHAND_DESCRIPTION: &str = include_str!("../prompts/bash_freehand.md");
#[cfg(windows)]
const FREEHAND_DESCRIPTION: &str = concat!(
    include_str!("../prompts/bash_freehand.md"),
    "\n",
    include_str!("../prompts/bash_windows.md"),
);

#[derive(Default)]
pub struct BashTool {
    definition: DefinitionCache,
    /// Describe `bash` as the only tool (profile `freehand`).
    freehand: bool,
}

impl BashTool {
    /// The shared `bash` of the freehand profile: one instance, so its definition is
    /// built once and stays byte-stable for the prefix cache.
    pub fn freehand() -> Arc<dyn Tool> {
        static TOOL: LazyLock<Arc<BashTool>> = LazyLock::new(|| {
            Arc::new(BashTool {
                freehand: true,
                ..BashTool::default()
            })
        });
        TOOL.clone()
    }
}

/// `pub(crate)` so `batch` can reuse the validated shape for its bash ops.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct BashInput {
    pub(crate) command: String,
    pub(crate) background: bool,
    pub(crate) timeout_secs: Option<u64>,
    pub(crate) label: Option<String>,
}

#[async_trait]
impl Tool for BashTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        if self.freehand {
            FREEHAND_DESCRIPTION.trim()
        } else {
            DESCRIPTION.trim()
        }
    }
    fn definition_cache(&self) -> Option<&DefinitionCache> {
        Some(&self.definition)
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["command"],
            "properties": {
                "command": {"type": "string", "description": "Command line for `sh -c`."},
                "background": {"type": "boolean", "default": false, "description": "Return a task id immediately instead of waiting."},
                "timeout_secs": {"type": "integer", "minimum": 1, "description": "Kill the command after this many seconds (default: none for background, 3600 otherwise)."},
                "label": {"type": "string", "description": "Short label for the task list, e.g. `cargo test`."}
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Exec
    }

    /// A plain read (`pled_harness_risk::is_side_effect_free`) that the risk
    /// classifier finds `Safe`, which the permission matrix allows in every
    /// mode without a prompt. Anything else keeps its place in the sequence,
    /// so a command that may write or ask stays ordered against its neighbours.
    ///
    /// Stricter than the Plan-mode allowlist (`is_read_only`) on purpose:
    /// that one also admits `sed`/`awk` scripts, `xargs`, `env` and tool
    /// versions by reading their arguments, which is fine for "leaves the
    /// project as it was" but not for "may run while another call runs" — a
    /// miss there is a silent race, not a refused command.
    fn runs_concurrently(&self, input: &Value, cwd: &std::path::Path) -> bool {
        let Some(command) = input.get("command").and_then(Value::as_str) else {
            return false;
        };
        pled_harness_risk::is_side_effect_free(command)
            && pled_harness_risk::classify(command, cwd).level == pled_harness_risk::RiskLevel::Safe
    }

    /// 1. `pled_harness_risk::classify(command, cwd)`; in `Mode::Plan` the command must also
    ///    satisfy `pled_harness_risk::is_read_only`, else `ToolError::Denied` without prompting.
    /// 2. `ctx.require_permission("Bash: <first 60 chars>", command + risk summary, Some(risk))`
    ///    (the host applies the matrix; Safe returns Allow without asking).
    /// 3. `host.spawn_task(TaskSpec{...})`; `background: true` → return
    ///    `{task_id, status: running}` immediately, title `Bash <label>`,
    ///    `ToolOutput.task = Some(id)`.
    /// 4. Foreground: `host.wait_task(id, yield_after, false)`; `Finished` → output from
    ///    `host.task_output` (head+tail, capped) + exit code line; `Timeout` → the task
    ///    keeps running: output `Command still running after Ns; backgrounded as
    ///    <id>. Do not poll ...\nLatest output:\n<tail>`, `ToolOutput.task = Some(id)`.
    ///    The wait itself hands the task to the background, so its end arrives as
    ///    `<task_finished>`; a `Finished` wait means this result is the only report.
    /// `yield_after` comes from `ctx` (`ToolCtx::exec_yield_after`, added below).
    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<BashInput>(input)?;
        if args.command.trim().is_empty() {
            return Err(ToolError::invalid("command cannot be empty"));
        }

        // A lone plain read, search or listing has a dedicated tool. Refusing it cost the
        // model a whole request, so: a plain `cat FILE` runs as `read` (the read is
        // recorded and a big file comes back as an outline), anything else runs as
        // written with a pointer to the tool. Pipes, chains and redirects never qualify.
        let hint = if ctx.host.intercept_plain_commands() {
            pled_harness_risk::intercept::intercept(&args.command, |tool| {
                ctx.tools.get(tool).is_some()
            })
        } else {
            None
        };
        if hint.is_some()
            && let Some(path) = pled_harness_risk::intercept::plain_cat(&args.command)
            && let Some(read) = ctx.tools.get(super::read::NAME)
        {
            let read_ctx = ctx.clone().with_tool(super::read::NAME, read.kind());
            let mut out = read.call(json!({ "path": path }), &read_ctx).await?;
            let prefix = format!("(ran as `read {path}`)\n");
            out.reads.shift(prefix.len());
            out.content.insert_str(0, &prefix);
            return Ok(out);
        }
        let hint = hint.map(|hit| format!("Hint: {}", hit.message));

        // A lone `pled mcp call <server> <tool>` is an MCP tool call, not a shell
        // command: it asks as the native `<server>__<tool>` would (Plan mode denies
        // it through that same matrix). Any other line goes through the shell rules,
        // which rate a `pled mcp call` anywhere inside it `Confirm`.
        if let Some(pled_harness_risk::mcp_cli::McpCli::Call {
            server,
            tool,
            args: json,
        }) = pled_harness_risk::mcp_cli::parse(&args.command)
        {
            bash_mcp::require_call_permission(ctx, &server, &tool, json.as_deref()).await?;
        } else {
            let assessment = pled_harness_risk::classify(&args.command, &ctx.cwd);
            if ctx.mode == pled_harness_types::Mode::Plan
                && !pled_harness_risk::is_read_only(&args.command)
            {
                return Err(ToolError::Denied(
                    "command is not read-only in Plan mode".to_string(),
                ));
            }
            ctx.host
                .ledger_check_bash(&ctx.agent, &args.command, &ctx.cwd)
                .await?;

            let first_60: String = args.command.chars().take(60).collect();
            let perm_title = format!("Bash: {first_60}");
            let detail = if let Some(summary) = assessment.summary() {
                format!("{}\n\nRisk: {summary}", args.command)
            } else {
                args.command.clone()
            };
            ctx.require_permission_on(
                Some(PermissionSubject::Commands(vec![args.command.clone()])),
                perm_title,
                detail,
                Some(assessment.level),
            )
            .await?;
        }

        // A pure pipeline of supported text utilities (`wc -l f | sort -n`) runs in-process:
        // no fork, same output shape. Anything else, or any failure, takes the normal path.
        if !args.background
            && let Some(out) = super::in_process::try_in_process(&args.command, &ctx.cwd).await
        {
            let (mut content, preview) = super::in_process::render_for_bash(&out);
            if let Some(hint) = &hint {
                content.push('\n');
                content.push_str(hint);
            }
            let label = args
                .label
                .clone()
                .unwrap_or_else(|| pled_harness_types::task_label_from_command(&args.command));
            let mut result = ToolOutput::text(content)
                .with_title(format!("Bash {label} [in-process]"))
                .with_preview(preview);
            result.is_error = out.code != 0;
            return Ok(result);
        }

        // Judged before the run: "rewrites an existing file" must not see a file
        // the command itself is about to create. An in-process pipeline above
        // never writes, so only a real shell run can earn the hint. Freehand
        // sessions have no `edit` tool, so omit the hint there.
        let in_place =
            !self.freehand && pled_harness_risk::edits_files_in_place(&args.command, &ctx.cwd);
        let mut out = run_authorized(args, ctx, Some(ctx.call_id.clone())).await?;
        for hint in [in_place.then_some(IN_PLACE_HINT), hint.as_deref()]
            .into_iter()
            .flatten()
        {
            out.content.push('\n');
            out.content.push_str(hint);
        }
        Ok(out)
    }
}

/// Appended to the model-facing result (never the cell preview) when a command
/// edited files in place; nothing is blocked.
pub(crate) const IN_PLACE_HINT: &str = "Hint: this command rewrote a file in place, outside \
     the diff review. Prefer `edit` (line anchors; `old_string` with `regex`, or `files` for a \
     replace across many files).";

/// Spawn/wait/output — everything `call` does after classification and the
/// permission gate. `batch` reaches this for ops it has already checked with
/// `pled_harness_risk::is_read_only` and covered with its combined permission request,
/// so the command must already be authorized. `live_row`: the call whose
/// transcript row draws a foreground run's output as it comes; `batch` passes
/// its own row for a lone shell op and `None` for several, which run side by
/// side under that one row.
pub(crate) async fn run_authorized(
    args: BashInput,
    ctx: &ToolCtx,
    live_row: Option<pled_harness_types::CallId>,
) -> Result<ToolOutput, ToolError> {
    ssh_multiplex::check_and_warn(&args.command, ctx.host.as_ref()).await;

    let label = args
        .label
        .clone()
        .unwrap_or_else(|| pled_harness_types::task_label_from_command(&args.command));
    let tool_title = format!("Bash {label}");

    let timeout = if args.background {
        None
    } else {
        args.timeout_secs
            .map(Duration::from_secs)
            .or(Some(ctx.exec_default_timeout))
    };

    let mut spec = pled_harness_exec::TaskSpec::new(
        ctx.session.clone(),
        ctx.agent.clone(),
        args.command.clone(),
        ctx.cwd.clone(),
    );
    spec.label = args.label.clone();
    spec.background = args.background;
    spec.timeout = timeout;
    if !args.background {
        spec.call = live_row;
        // An interrupted call drops its guard: a plain read is killed then,
        // anything else is handed to the background and announced. Decided
        // here, with the spec, so it holds from the moment the task exists.
        spec.kill_if_abandoned = pled_harness_risk::is_side_effect_free(&args.command);
    }

    // Cancelling the call also abandons a wait in the exec admission queue.
    spec.cancel = Some(ctx.cancel.clone());

    // The embedded shell (Windows) judges each command again once expanded, against the
    // risk this call was cleared at, and reports the errors a hint helps with to a file
    // this call owns (deleted when the call ends, so a backgrounded run reports nothing).
    let mut report = None;
    if pled_harness_exec::shell::uses_shell_worker() {
        use pled_harness_types::shell_worker::{REPORT_ENV, RISK_CEILING_ENV, risk_name};
        let cleared = pled_harness_risk::classify(&args.command, &ctx.cwd).level;
        let ceiling = bash_shell::risk_ceiling(ctx.mode, cleared);
        spec.env
            .push((RISK_CEILING_ENV.to_string(), risk_name(ceiling).to_string()));
        if !args.background {
            report = tempfile::Builder::new()
                .prefix("pled-shell-")
                .suffix(".json")
                .tempfile()
                .ok()
                .map(tempfile::NamedTempFile::into_temp_path);
        }
        if let Some(path) = &report {
            spec.env
                .push((REPORT_ENV.to_string(), path.to_string_lossy().into_owned()));
        }
    }

    // When all process slots are busy `spawn_task` queues (FIFO). A spawn that is still
    // pending after `SLOT_WAIT_NOTICE` is most likely queued: say so in the live row.
    let spawn = ctx.host.spawn_task(spec);
    tokio::pin!(spawn);
    let spawned = tokio::select! {
        r = &mut spawn => r,
        () = tokio::time::sleep(SLOT_WAIT_NOTICE) => {
            ctx.host.emit_preview(&ctx.call_id, "waiting for a process slot...".to_string());
            spawn.await
        }
    };
    let spawned = match spawned {
        Ok(spawned) => spawned,
        Err(_) if ctx.cancel.is_cancelled() => return Err(ToolError::Cancelled),
        Err(e) => return Err(e),
    };
    let id = spawned.id;

    if args.background {
        let content = format!(
            "task_id: {id}\nstatus: running\nDo not poll, sleep, or run filler commands. Continue other independent work or end your turn (no tool calls); <task_finished> wakes you when it ends."
        );
        let preview = format!("task {id} running in background");
        return Ok(ToolOutput::text(content)
            .with_title(tool_title)
            .with_preview(preview)
            .with_task(id));
    }

    // Held until the result is in hand; an interrupted call drops it, which
    // backgrounds the command (its end is announced, without waking the agent
    // after a user interrupt), or kills a plain read nobody needs any more.
    // An end the call never delivered is announced as well.
    let foreground = spawned.foreground;
    let mut result = foreground_result(&id, ctx, tool_title, timeout).await;
    if let Some(guard) = foreground
        && !matches!(result, Err(ToolError::Cancelled))
    {
        guard.delivered();
    }
    // Only a finished run has written its report; the hints go to the model, not the row.
    if let (Ok(out), Some(path)) = (&mut result, &report)
        && out.task.is_none()
        && let Ok(content) = tokio::fs::read_to_string(path).await
        && let Some(hints) =
            bash_shell::hints(&pled_harness_types::shell_worker::parse_report(&content))
    {
        out.content.push('\n');
        out.content.push_str(&hints);
    }
    result
}

/// Wait for a foreground task and turn its end, or the hand-off to the
/// background, into the call's result.
async fn foreground_result(
    id: &pled_harness_types::TaskId,
    ctx: &ToolCtx,
    tool_title: String,
    timeout: Option<Duration>,
) -> Result<ToolOutput, ToolError> {
    let id = id.clone();
    let outcome = ctx.host.wait_task(&id, ctx.exec_yield_after, false).await;
    match outcome {
        WaitOutcome::Finished => {
            let info = ctx.host.task_info(&id);
            // A killed command has no exit code; saying `0` for it would
            // read as success.
            let timed_out = info.as_ref().is_some_and(|i| i.timed_out);
            let exit_code = info.as_ref().and_then(|i| i.exit_code).unwrap_or(0);
            let total_bytes = info.map_or(0, |i| i.output_bytes);
            // Head+tail, not a tail: the first error of a long build is
            // usually the one that matters. The exec buffer's own head/tail caps
            // bound it here; the turn loop cuts what the model receives to
            // `tool_output_cap_chars`, keeping the exit line at the tail.
            let mut content = ctx.host.task_output(&id, usize::MAX).await?;
            let mut preview = preview_body(&content);
            // Past the exec buffer's 80 KB its own `bytes omitted` marker sits
            // in the middle the char cap cuts away, so the real size is named
            // on the last line whenever the model is not seeing all of it.
            let shown_all = total_bytes <= content.len() as u64;
            // Noise the model never needs (colour codes, progress redraws, build
            // chatter) is cut here; the row preview above keeps the raw view.
            content = compact_shell_output(&content);
            if !content.ends_with('\n') {
                content.push('\n');
            }
            if timed_out {
                // `timeout` is always set for a foreground call; the fallback
                // only keeps the marker well-formed.
                let secs = timeout.map_or(0, |t| t.as_secs());
                let line = pled_harness_types::bash_marker::timed_out_line(secs);
                content.push_str(&line);
                push_marker(&mut preview, &line);
            } else if shown_all {
                content.push_str(&format!("[exit code {exit_code}]"));
            } else {
                content.push_str(&format!(
                    "[exit code {exit_code}, {total_bytes} bytes total]"
                ));
            }
            if !timed_out && exit_code != 0 {
                push_marker(&mut preview, &format!("[exit code {exit_code}]"));
            }

            let mut out = ToolOutput::text(content)
                .with_title(tool_title)
                .with_preview(preview);
            out.output_task = Some(id);
            if timed_out || exit_code != 0 {
                out.is_error = true;
            }
            Ok(out)
        }
        WaitOutcome::Timeout | WaitOutcome::Progress => {
            let tail_lines = ctx.host.task_tail(&id, 40).await.unwrap_or_default();
            // 40 lines can still be the whole 64 KB tail buffer (progress
            // bars redraw with `\r`, never `\n`); the turn loop's cap bounds it.
            let tail_joined = compact_shell_output(&tail_lines.join("\n"));
            let secs = if ctx.exec_yield_after.subsec_millis() == 0 {
                format!("{}s", ctx.exec_yield_after.as_secs())
            } else {
                format!("{:.1}s", ctx.exec_yield_after.as_secs_f32())
            };
            let content = format!(
                "Command still running after {secs}; backgrounded as {id}. Do not poll, sleep, or run filler commands — continue other independent work or end your turn (no tool calls); <task_finished> wakes you.\nLatest output:\n{tail_joined}"
            );
            let preview = if tail_joined.trim().is_empty() {
                format!("task {id} moved to background")
            } else {
                preview_body(&tail_joined)
            };

            Ok(ToolOutput::text(content)
                .with_title(tool_title)
                .with_preview(preview)
                .with_task(id))
        }
        WaitOutcome::Cancelled => Err(ToolError::Cancelled),
    }
}

/// `line` on its own row at the end of a row preview, where the clients read
/// the outcome from.
fn push_marker(preview: &mut String, line: &str) {
    if !preview.is_empty() && !preview.ends_with('\n') {
        preview.push('\n');
    }
    preview.push_str(line);
}
