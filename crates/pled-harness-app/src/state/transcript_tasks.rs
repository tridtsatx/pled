//! How backgrounded tasks ended, for the tool rows that name them.
//!
//! A `bash` call that went to the background is recorded as `Backgrounded`
//! with its task id and never changes again; the task's own end arrives as
//! `Event::TaskUpdated`. The transcript keeps the outcome of each finished
//! task here so a row can say `exit 0` instead of repeating `running` forever.
//!
//! Cap: one small entry per finished backgrounded task of the session,
//! replaced wholesale by every snapshot (`seed_task_outcomes`). Nothing ticks.

use pled_harness_types::{TaskId, TaskInfo, TaskOutcome, TranscriptKind};

use super::{CellKind, Transcript, TranscriptRender};

impl<R: TranscriptRender> Transcript<R> {
    /// The outcome of a finished backgrounded task; `None` while it runs (or
    /// when the transcript never heard of it).
    pub fn task_outcome(&self, task: &TaskId) -> Option<TaskOutcome> {
        self.task_outcomes.get(task).copied()
    }

    /// Whether `info` would change what a row reports: a backgrounded task
    /// that ended, with an outcome other than the one already recorded. The
    /// output a running task keeps producing never does.
    pub fn task_outcome_changes(&self, info: &TaskInfo) -> bool {
        info.backgrounded
            && info.status.is_terminal()
            && self.task_outcome(&info.id) != Some(info.outcome())
    }

    /// Records the end of a backgrounded task and bumps the version of the
    /// tool cells that name it, so every renderer's cache redraws them.
    /// Returns whether anything changed.
    pub fn apply_task_update(&mut self, info: &TaskInfo) -> bool {
        if !self.task_outcome_changes(info) {
            return false;
        }
        self.task_outcomes.insert(info.id.clone(), info.outcome());
        self.bump_task_cells(&info.id);
        true
    }

    /// Bumps the version of the tool cells that name `task`, so every renderer's cache
    /// redraws them.
    fn bump_task_cells(&mut self, task: &TaskId) {
        for cell in &mut self.cells {
            if matches!(
                &cell.kind,
                CellKind::Item(TranscriptKind::ToolCall { task: Some(named), .. }) if named == task
            ) {
                cell.version = cell.version.wrapping_add(1);
            }
        }
    }

    /// Replaces the outcomes with those of `tasks` (a snapshot). The cells
    /// were just replaced too, so there is nothing to bump.
    pub fn seed_task_outcomes(&mut self, tasks: &[TaskInfo]) {
        self.task_outcomes = tasks
            .iter()
            .filter(|task| task.backgrounded && task.status.is_terminal())
            .map(|task| (task.id.clone(), task.outcome()))
            .collect();
    }
}

#[cfg(test)]
#[path = "transcript_tasks_tests.rs"]
mod transcript_tasks_tests;
