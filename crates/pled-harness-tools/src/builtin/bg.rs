//! `bg`: manage background tasks.

use async_trait::async_trait;
use pled_harness_types::TaskId;
use serde::Deserialize;
use serde_json::{Value, json};

use super::bash_compact::compact_shell_output;
use super::helpers::{parse_input, preview_body};
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "bg";

/// Model-facing description; see `prompts/bg.md` for the convention.
const DESCRIPTION: &str = include_str!("../prompts/bg.md");

/// `tail` lines when the call names none.
const DEFAULT_TAIL_LINES: usize = 40;
/// Longest command shown in `status`.
const STATUS_CMD_CHARS: usize = 160;

#[derive(Default)]
pub struct BgTool {
    definition: DefinitionCache,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BgInput {
    action: String,
    task_id: Option<String>,
    lines: Option<usize>,
    current: Option<u64>,
    total: Option<u64>,
    percent: Option<f64>,
    message: Option<String>,
}

#[async_trait]
impl Tool for BgTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        DESCRIPTION.trim()
    }
    fn definition_cache(&self) -> Option<&DefinitionCache> {
        Some(&self.definition)
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["action"],
            "properties": {
                "action": {"type": "string", "enum": ["list", "status", "tail", "kill", "progress"]},
                "task_id": {"type": "string"},
                "lines": {"type": "integer", "minimum": 1, "default": 40},
                "current": {"type": "integer"},
                "total": {"type": "integer"},
                "percent": {"type": "number"},
                "message": {"type": "string"}
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Control
    }

    /// `list`: one line per task `<id> <status> <label> <duration> [<progress>]`;
    /// `status`: two dense lines (state, command); `tail`: last N lines; `kill`: `host.kill_task`;
    /// `progress`: `host.report_task_progress` with source Reported. Missing
    /// task_id where required → InvalidInput.
    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<BgInput>(input)?;
        match args.action.as_str() {
            "list" => {
                let tasks = ctx.host.list_tasks();
                if tasks.is_empty() {
                    return Ok(ToolOutput::text("No background tasks.").with_title("bg list"));
                }
                let now_ms = pled_harness_types::now_ms();
                let mut lines = Vec::new();
                for task in &tasks {
                    let status_str = match task.status {
                        pled_harness_types::TaskStatus::Running => "running",
                        pled_harness_types::TaskStatus::Completed => "completed",
                        pled_harness_types::TaskStatus::Failed => "failed",
                        pled_harness_types::TaskStatus::Killed => "killed",
                    };
                    let dur_s = task.duration_ms(now_ms) / 1000;
                    let progress_str = task
                        .progress
                        .as_ref()
                        .and_then(|p| p.short_label())
                        .map(|l| format!(" [{l}]"))
                        .unwrap_or_default();
                    lines.push(format!(
                        "{} {} {} {}s{}",
                        task.id, status_str, task.label, dur_s, progress_str
                    ));
                }
                let content = lines.join("\n");
                let preview = preview_body(&content);
                Ok(ToolOutput::text(content)
                    .with_title("bg list")
                    .with_preview(preview))
            }
            "status" => {
                let task_id_str = args
                    .task_id
                    .ok_or_else(|| ToolError::invalid("task_id is required for status"))?;
                let id = TaskId::new(task_id_str);
                let info = ctx
                    .host
                    .task_info(&id)
                    .ok_or_else(|| ToolError::invalid(format!("task not found: {id}")))?;
                let dur_s = info.duration_ms(pled_harness_types::now_ms()) / 1000;
                let exit = info
                    .exit_code
                    .map(|c| format!(", exit {c}"))
                    .unwrap_or_default();
                let progress = info
                    .progress
                    .as_ref()
                    .and_then(|p| p.short_label())
                    .map(|l| format!(", {l}"))
                    .unwrap_or_default();
                let status = match info.status {
                    pled_harness_types::TaskStatus::Running => "running",
                    pled_harness_types::TaskStatus::Completed => "completed",
                    pled_harness_types::TaskStatus::Failed => "failed",
                    pled_harness_types::TaskStatus::Killed => "killed",
                };
                let cmd = one_line(&info.command, STATUS_CMD_CHARS);
                let out = format!(
                    "task {}: {status} ({dur_s}s{exit}, {} B{progress})\ncmd: {cmd}",
                    info.id, info.output_bytes,
                );
                let content = out;
                let preview = preview_body(&content);
                Ok(ToolOutput::text(content)
                    .with_title(format!("bg status {id}"))
                    .with_preview(preview))
            }
            "tail" => {
                let task_id_str = args
                    .task_id
                    .ok_or_else(|| ToolError::invalid("task_id is required for tail"))?;
                let id = TaskId::new(task_id_str);
                let lines = args.lines.unwrap_or(DEFAULT_TAIL_LINES);
                let tail_lines = ctx.host.task_tail(&id, lines).await?;
                let content = compact_shell_output(&tail_lines.join("\n"));
                let preview = preview_body(&content);
                Ok(ToolOutput::text(content)
                    .with_title(format!("bg tail {id}"))
                    .with_preview(preview))
            }
            "kill" => {
                let task_id_str = args
                    .task_id
                    .ok_or_else(|| ToolError::invalid("task_id is required for kill"))?;
                let id = TaskId::new(task_id_str);
                ctx.host.kill_task(&id).await?;
                let text = format!("Task {id} killed.");
                Ok(ToolOutput::text(text)
                    .with_title(format!("bg kill {id}"))
                    .with_preview("killed"))
            }
            "progress" => {
                let task_id_str = args
                    .task_id
                    .ok_or_else(|| ToolError::invalid("task_id is required for progress"))?;
                let id = TaskId::new(task_id_str);
                let progress = pled_harness_types::TaskProgress {
                    current: args.current,
                    total: args.total,
                    percent: args.percent.map(|p| p as f32),
                    message: args.message,
                    source: pled_harness_types::ProgressSource::Reported,
                    updated_at_ms: pled_harness_types::now_ms(),
                }
                .normalize();
                ctx.host.report_task_progress(&id, progress)?;
                let text = format!("Reported progress for task {id}.");
                Ok(ToolOutput::text(text)
                    .with_title(format!("bg progress {id}"))
                    .with_preview("progress reported"))
            }
            other => Err(ToolError::invalid(format!("unknown action: {other}"))),
        }
    }
}

/// `text` on one line (whitespace runs folded), cut to `max` chars with `…`.
fn one_line(text: &str, max: usize) -> String {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if folded.chars().count() <= max {
        return folded;
    }
    let mut out: String = folded.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
