//! How a background task ended, as a transcript row shows it.

use crate::state::{TaskInfo, TaskStatus};

/// The part of a [`TaskInfo`] a tool row reports: whether the task is still
/// running and how it ended. `output_bytes`, progress and the like change
/// constantly and stay out of it, so comparing outcomes tells "the row's text
/// would change" from "only the output grew".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskOutcome {
    pub status: TaskStatus,
    pub exit_code: Option<i32>,
    /// The task's own timeout killed it (it has no exit code then).
    pub timed_out: bool,
}

impl TaskOutcome {
    /// `running`, `exit 0`, `exit 1`, `timed out`, `killed`; `done` / `failed`
    /// when the task ended without an exit code.
    pub fn label(&self) -> String {
        match (self.status, self.exit_code) {
            (TaskStatus::Running, _) => "running".to_owned(),
            (TaskStatus::Killed, _) => "killed".to_owned(),
            (TaskStatus::Failed, None) if self.timed_out => "timed out".to_owned(),
            (TaskStatus::Completed | TaskStatus::Failed, Some(code)) => format!("exit {code}"),
            (TaskStatus::Completed, None) => "done".to_owned(),
            (TaskStatus::Failed, None) => "failed".to_owned(),
        }
    }
}

impl TaskInfo {
    pub fn outcome(&self) -> TaskOutcome {
        TaskOutcome {
            status: self.status,
            exit_code: self.exit_code,
            timed_out: self.timed_out,
        }
    }
}

#[cfg(test)]
#[path = "task_outcome_tests.rs"]
mod task_outcome_tests;
