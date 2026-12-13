//! A backgrounded call whose task has ended, drawn as the call it turned out to be.
//!
//! The call is recorded as `Backgrounded` with a `task N running in background`
//! preview and never changes; the task's end arrives separately (see
//! `Transcript::task_outcome`). The card then reads like a foreground call
//! that finished: `✔` for a task that exited 0, `✘` for one that failed or was
//! killed. The body is what the task printed (its last lines, once they have
//! arrived: `TaskOutputCache`) and, closing it like the `Exited with code N`
//! row of a foreground call, how it ended. The outcome goes last because a
//! failed card folds to the end of its output; before the tail arrives it is
//! the only row.

use pled_harness_app::state::task_output::TaskOutputTail;
use pled_harness_i18n::t;
use pled_harness_types::transcript::ToolStatus;
use pled_harness_types::{TaskOutcome, TaskStatus, TranscriptKind};

/// The call of `kind` with its task's end (and `tail`, its output, when known)
/// folded in; `None` when `kind` is not a backgrounded call that names a task,
/// or the task still runs.
pub(super) fn ended_call(
    kind: &TranscriptKind,
    outcome: TaskOutcome,
    tail: Option<&TaskOutputTail>,
) -> Option<TranscriptKind> {
    let status = match outcome.status {
        TaskStatus::Running => return None,
        TaskStatus::Completed => ToolStatus::Ok,
        TaskStatus::Failed | TaskStatus::Killed => ToolStatus::Error,
    };
    let TranscriptKind::ToolCall {
        status: ToolStatus::Backgrounded,
        task: Some(task),
        ..
    } = kind
    else {
        return None;
    };
    let mut ended = kind.clone();
    if let TranscriptKind::ToolCall {
        status: slot,
        preview,
        ..
    } = &mut ended
    {
        *slot = status;
        *preview = ended_preview(task.as_str(), outcome, tail);
    }
    Some(ended)
}

fn ended_preview(task: &str, outcome: TaskOutcome, tail: Option<&TaskOutputTail>) -> String {
    let label = match (outcome.status, outcome.exit_code) {
        (TaskStatus::Running, _) => t!("tui-toolcell-task-running", id = task),
        (TaskStatus::Killed, _) => t!("tui-toolcell-task-killed", id = task),
        (TaskStatus::Failed, None) if outcome.timed_out => {
            t!("tui-toolcell-task-timed-out", id = task)
        }
        (TaskStatus::Completed | TaskStatus::Failed, Some(code)) => {
            t!("tui-toolcell-task-exit", id = task, code = code)
        }
        (TaskStatus::Completed, None) => t!("tui-toolcell-task-done", id = task),
        (TaskStatus::Failed, None) => t!("tui-toolcell-task-failed", id = task),
    };
    let Some(tail) = tail.filter(|tail| !tail.text.trim().is_empty()) else {
        return label;
    };
    let cut = if tail.cut {
        format!("{}\n", t!("tui-toolcell-earlier-output-cut"))
    } else {
        String::new()
    };
    format!("{cut}{}\n{label}", tail.text.trim_end())
}

#[cfg(test)]
#[path = "toolcell_task_tests.rs"]
mod toolcell_task_tests;
