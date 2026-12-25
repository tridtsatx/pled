//! The output a finished background command's row shows inline.
//!
//! A bash call that went to the background is recorded with `task N running…` and never
//! changes; how the task ended reaches the row from the task's events (`TaskOutcome`), its
//! output does not. The row asks for the last [`TAIL_LINES`] lines (`Request::GetTaskOutput`,
//! one more than it shows, to know whether anything came before) when it is expanded, and
//! again once the task it showed as running has ended.
//!
//! Owner: `AppModel`. Cap: [`MAX_TASK_TAILS`] tails of at most [`MAX_TAIL_BYTES`] each, oldest
//! dropped first; [`MAX_WANTED`] tasks remembered as shown. Cleared with the tool-details cache
//! (session switch, context clear). Nothing runs while idle: a fetch is a click or a task end.

use std::collections::{HashMap, HashSet, VecDeque};

use pled_harness_types::TaskId;

/// Lines a row shows.
pub const TAIL_LINES: usize = 80;
/// Bytes kept of those lines (`\r` progress bars make a line arbitrarily long).
pub const MAX_TAIL_BYTES: usize = 32 * 1024;
pub const MAX_TASK_TAILS: usize = 64;
/// Tasks whose row was expanded and whose tail is therefore refetched when they end.
const MAX_WANTED: usize = 64;
/// Fetches in flight at once.
const MAX_IN_FLIGHT: usize = 16;

/// What the row draws of a finished task's output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskTail {
    /// The last lines, joined, cut to [`MAX_TAIL_BYTES`] from the front.
    pub text: String,
    /// Earlier output exists that `text` does not show.
    pub cut: bool,
}

impl TaskTail {
    /// The tail of `lines`, the last of the task's output the daemon returned (at most
    /// `TAIL_LINES + 1` of them: one beyond what is shown says there was more).
    pub fn from_lines(lines: &[String]) -> Self {
        let mut cut = lines.len() > TAIL_LINES;
        let shown = &lines[lines.len().saturating_sub(TAIL_LINES)..];
        let mut text = shown.join("\n");
        if text.len() > MAX_TAIL_BYTES {
            let mut start = text.len() - MAX_TAIL_BYTES;
            while !text.is_char_boundary(start) {
                start += 1;
            }
            // Begin on a whole line when the cut left one.
            if let Some(newline) = text[start..].find('\n') {
                start += newline + 1;
            }
            text.drain(..start);
            cut = true;
        }
        Self { text, cut }
    }
}

/// Result of fetching a finished background task's inline tail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskTailState {
    Loaded(TaskTail),
    Unavailable(Option<String>),
}

#[derive(Clone, Debug, Default)]
pub struct TaskTailCache {
    entries: HashMap<TaskId, TaskTailState>,
    order: VecDeque<TaskId>,
    in_flight: HashSet<TaskId>,
    wanted: VecDeque<TaskId>,
    version: u64,
}

impl TaskTailCache {
    pub fn get(&self, task: &TaskId) -> Option<&TaskTail> {
        match self.entries.get(task) {
            Some(TaskTailState::Loaded(tail)) => Some(tail),
            Some(TaskTailState::Unavailable(_)) | None => None,
        }
    }

    pub fn state(&self, task: &TaskId) -> Option<&TaskTailState> {
        self.entries.get(task)
    }

    /// Bumped whenever a tail is stored or dropped, so rows that draw one rebuild.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// A row of `task` was expanded: remember it, and say whether to ask the daemon now.
    pub fn begin_fetch(&mut self, task: &TaskId) -> bool {
        if !self.wanted.contains(task) {
            if self.wanted.len() >= MAX_WANTED {
                self.wanted.pop_front();
            }
            self.wanted.push_back(task.clone());
        }
        self.start(task)
    }

    /// Explicit expand/retry: clears a cached `Unavailable` outcome and fetches again.
    pub fn retry_fetch(&mut self, task: &TaskId) -> bool {
        if matches!(self.entries.get(task), Some(TaskTailState::Unavailable(_))) {
            self.entries.remove(task);
            self.order.retain(|id| id != task);
            self.version = self.version.wrapping_add(1);
        }
        self.begin_fetch(task)
    }

    fn start(&mut self, task: &TaskId) -> bool {
        if self.entries.contains_key(task)
            || self.in_flight.contains(task)
            || self.in_flight.len() >= MAX_IN_FLIGHT
        {
            return false;
        }
        self.in_flight.insert(task.clone());
        true
    }

    /// The fetch failed; the row draws without output and a later expand may ask again.
    pub fn fail_fetch(&mut self, task: &TaskId) {
        self.in_flight.remove(task);
    }

    fn store(&mut self, task: TaskId, state: TaskTailState) {
        self.in_flight.remove(&task);
        if self.entries.insert(task.clone(), state).is_none() {
            while self.entries.len() > MAX_TASK_TAILS {
                let Some(oldest) = self.order.pop_front() else {
                    self.entries.clear();
                    break;
                };
                self.entries.remove(&oldest);
            }
            self.order.push_back(task);
        }
        self.version = self.version.wrapping_add(1);
    }

    pub fn insert(&mut self, task: TaskId, tail: TaskTail) {
        self.store(task, TaskTailState::Loaded(tail));
    }

    /// Records that `task`'s output cannot be loaded so the row leaves the loading state.
    pub fn mark_unavailable(&mut self, task: TaskId, reason: Option<String>) {
        self.store(task, TaskTailState::Unavailable(reason));
    }

    /// `task` ended. A tail fetched while it ran is stale: drop it, and when a row showed the
    /// task, say to fetch again.
    pub fn on_ended(&mut self, task: &TaskId) -> bool {
        if self.entries.remove(task).is_some() {
            self.order.retain(|id| id != task);
            self.version = self.version.wrapping_add(1);
        }
        // A fetch already in flight started before the end: its answer may predate it.
        self.in_flight.remove(task);
        self.wanted.contains(task) && self.start(task)
    }

    pub fn clear(&mut self) {
        if !self.entries.is_empty() {
            self.version = self.version.wrapping_add(1);
        }
        self.entries.clear();
        self.order.clear();
        self.in_flight.clear();
        self.wanted.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
#[path = "task_tails_tests.rs"]
mod task_tails_tests;
