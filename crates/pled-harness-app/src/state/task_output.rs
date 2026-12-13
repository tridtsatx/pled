//! The output tails finished background tasks show on their transcript cards.
//!
//! A `bash` call that went to the background is recorded once and never changes; what the
//! task printed reaches its card only through `Request::GetTaskOutput`. The draw path says
//! which tasks have a card on screen ([`TaskOutputCache::want`]), the frontend sends the
//! requests it hands out ([`TaskOutputCache::take_requests`]) and files the answers
//! ([`TaskOutputCache::insert`] / [`TaskOutputCache::fail_fetch`]).
//!
//! Owner: `Transcript`, which clears it with the cells (`reset`: session switch, `/clear`)
//! and bumps the version of the cards a stored tail concerns. Cap: [`MAX_TASK_TAILS`] tails of
//! at most [`MAX_TAIL_BYTES`] each (oldest dropped first), [`MAX_IN_FLIGHT`] reads at once.
//! Nothing runs while idle: a read is asked for by a frame that shows a finished task's card.

use std::collections::{HashMap, HashSet, VecDeque};

use pled_harness_types::TaskId;

/// Lines a card shows.
pub const TAIL_LINES: usize = 80;
/// Bytes kept of those lines (`\r` progress bars make a line arbitrarily long).
pub const MAX_TAIL_BYTES: usize = 32 * 1024;
pub const MAX_TASK_TAILS: usize = 16;
/// Reads in flight at once.
pub const MAX_IN_FLIGHT: usize = 8;

/// What a card draws of a finished task's output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskOutputTail {
    /// The last lines, joined, cut to [`MAX_TAIL_BYTES`] from the front. ANSI escapes are
    /// still in it: the renderer strips them.
    pub text: String,
    /// Earlier output exists that `text` does not show.
    pub cut: bool,
}

impl TaskOutputTail {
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

#[derive(Debug, Default)]
pub struct TaskOutputCache {
    entries: HashMap<TaskId, TaskOutputTail>,
    /// Insertion order of `entries`, oldest first.
    order: VecDeque<TaskId>,
    in_flight: HashSet<TaskId>,
    /// Reads booked by `want`, not yet handed to the frontend.
    outbox: Vec<TaskId>,
}

impl TaskOutputCache {
    pub fn get(&self, task: &TaskId) -> Option<&TaskOutputTail> {
        self.entries.get(task)
    }

    /// A card of the finished `task` is on screen: book a read unless its tail is held,
    /// already being read, or [`MAX_IN_FLIGHT`] reads are out (a later frame asks again).
    /// Says whether a read was booked.
    pub fn want(&mut self, task: &TaskId) -> bool {
        if self.entries.contains_key(task)
            || self.in_flight.contains(task)
            || self.in_flight.len() >= MAX_IN_FLIGHT
        {
            return false;
        }
        self.in_flight.insert(task.clone());
        self.outbox.push(task.clone());
        true
    }

    /// The reads booked since the last call; the frontend sends each and answers with
    /// [`Self::insert`] or [`Self::fail_fetch`].
    pub fn take_requests(&mut self) -> Vec<TaskId> {
        std::mem::take(&mut self.outbox)
    }

    /// The read of `task` landed. An answer nobody is waiting for (the cache was cleared
    /// meanwhile) is dropped.
    pub fn insert(&mut self, task: TaskId, tail: TaskOutputTail) {
        if !self.in_flight.remove(&task) {
            return;
        }
        if self.entries.insert(task.clone(), tail).is_none() {
            while self.entries.len() > MAX_TASK_TAILS {
                let Some(oldest) = self.order.pop_front() else {
                    self.entries.clear();
                    break;
                };
                self.entries.remove(&oldest);
            }
            self.order.push_back(task);
        }
    }

    /// The read failed (the daemon no longer knows the task, or the link dropped): the card
    /// is kept without output. An empty tail is held rather than nothing, or every frame
    /// would ask again.
    pub fn fail_fetch(&mut self, task: &TaskId) {
        self.insert(task.clone(), TaskOutputTail::default());
    }

    /// A booked read that cannot be sent: forget the booking so a later frame books it again.
    pub fn cancel(&mut self, task: &TaskId) {
        self.in_flight.remove(task);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.in_flight.clear();
        self.outbox.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
#[path = "task_output_tests.rs"]
mod task_output_tests;
