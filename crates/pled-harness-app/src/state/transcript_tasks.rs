//! How backgrounded tasks ended, for the tool rows that name them.
//!
//! A `bash` call that went to the background is recorded as `Backgrounded`
//! with its task id and never changes again; the task's own end arrives as
//! `Event::TaskUpdated`. The transcript keeps the outcome of each finished
//! task here so a row can say `exit 0` instead of repeating `running` forever.
//!
//! Cap: one small entry per finished backgrounded task of the session,
//! replaced wholesale by every snapshot (`seed_task_outcomes`). Nothing ticks.
//!
//! What a finished task printed is not in any event: the cards on screen ask for it
//! (`want_task_tails`), the frontend reads it with `GetTaskOutput` and files it
//! (`apply_task_tail`). The tails are the capped `TaskOutputCache` (`task_output`).

use std::ops::Range;

use pled_harness_types::{TaskId, TaskInfo, TaskOutcome, ToolStatus, TranscriptKind};

use super::{CellKind, Transcript, TranscriptRender};
use crate::state::task_output::TaskOutputTail;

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

    /// The draw path: the cells drawn on content lines `window` that report a finished
    /// task ask for its output tail. The reads are handed out by `task_tails.take_requests`.
    pub fn want_task_tails(&mut self, window: Range<usize>) {
        if self.task_outcomes.is_empty() {
            return;
        }
        for cell in &self.cells {
            let CellKind::Item(TranscriptKind::ToolCall {
                status: ToolStatus::Backgrounded,
                task: Some(task),
                ..
            }) = &cell.kind
            else {
                continue;
            };
            if !self.task_outcomes.contains_key(task) {
                continue;
            }
            let on_screen = self
                .cell_line_index
                .get(&cell.id)
                .and_then(|&index| self.cell_lines.get(index))
                .is_some_and(|&(_, start, end)| start < window.end && window.start < end);
            if on_screen {
                self.task_tails.want(task);
            }
        }
    }

    /// The read of `task`'s output landed (`None`: it failed): the cards that name it
    /// redraw with it.
    pub fn apply_task_tail(&mut self, task: &TaskId, tail: Option<TaskOutputTail>) {
        match tail {
            Some(tail) => self.task_tails.insert(task.clone(), tail),
            None => self.task_tails.fail_fetch(task),
        }
        self.bump_task_cells(task);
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
