//! Turn admission, cancellation fences, step budgets and injection delivery.

use pled_harness_types::{TurnId, TurnStop, Usage};

use super::{AdmissionFinish, Agent, CancelledAdmissions, TurnAdmission};
use crate::notice_lock::{DueOrigin, Taken};

const MAX_CANCELLED_ADMISSIONS: usize = 1024;

impl CancelledAdmissions {
    fn insert(&mut self, message_id: &str) {
        if !self.ids.insert(message_id.to_owned()) {
            return;
        }
        self.order.push_back(message_id.to_owned());
        if self.order.len() > MAX_CANCELLED_ADMISSIONS
            && let Some(expired) = self.order.pop_front()
        {
            self.ids.remove(&expired);
        }
    }

    fn contains(&self, message_id: &str) -> bool {
        self.ids.contains(message_id)
    }
}

impl Agent {
    /// Count one model step; returns the count including it.
    pub(crate) fn count_step(&self) -> u32 {
        self.steps
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .saturating_add(1)
    }

    /// The running turn is ending because it reached `agents.max_turns`.
    pub(crate) fn mark_step_capped(&self) {
        self.step_capped
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the turn that just ended was cut by `agents.max_turns`; clears it.
    pub(crate) fn take_step_capped(&self) -> bool {
        self.step_capped
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    /// An explicit re-drive (resume, `continue`) starts a fresh step budget.
    pub(crate) fn reset_steps(&self) {
        self.steps.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    /// Everything queued or parked for a turn that is not coming. A stopped or
    /// closed agent must not release notices into whatever runs next, and the
    /// backlog it cannot drain must not keep the count the badge shows.
    pub(crate) fn discard_injections(&self) -> usize {
        let queued = self.injections.drain().len();
        self.notice_lock.discard_held();
        queued
    }

    /// Release the injections whose turn has come, and nothing earlier.
    ///
    /// The parked backlog drains first — a held item that arrived earlier must
    /// be delivered earlier — and at most one of them per
    /// [`DRAIN_INTERVAL_MS`](crate::notice_lock::DRAIN_INTERVAL_MS). Live
    /// traffic is never paced: a steer typed while the lock is on is the user
    /// waiting, not a backlog, and it drains at full speed behind the parked
    /// item.
    ///
    /// `None` means nothing was due. Everything returned must come back through
    /// [`Self::restore_due`] if the caller does not deliver it, or the release
    /// is spent on an item that never reached the model.
    pub fn take_due(&self, now: std::time::Instant) -> Option<Taken> {
        let mut items = Vec::new();
        let mut prev_due = None;
        if let Some(release) = self.notice_lock.take_held_due(now) {
            prev_due = release.prev_due;
            items.push(crate::notice_lock::TakenItem::held(release.entry));
        }
        for injection in self.injections.drain() {
            items.push(crate::notice_lock::TakenItem::queued(injection));
        }
        if items.is_empty() {
            return None;
        }
        Some(Taken::new(items, prev_due))
    }

    /// Put a [`Self::take_due`] batch back where it came from, deadline
    /// included. The exact inverse: a caller that declines a batch must leave
    /// the agent as if it had never looked.
    pub fn restore_due(&self, taken: Taken) {
        let mut queued = Vec::new();
        let mut parked = Vec::new();
        // Reversed, so each `push_front` below rebuilds the original order.
        for item in taken.items.into_iter().rev() {
            match item.origin {
                DueOrigin::Held => parked.push(item),
                DueOrigin::Queue => queued.push(item.injection),
            }
        }
        for item in parked {
            if let Some(entry) = item.entry {
                self.notice_lock.restore_held_due(entry, taken.prev_due);
            }
        }
        self.injections.restore(queued);
    }

    /// How long until the next paced release, `None` when none is scheduled.
    pub fn next_release_in(&self, now: std::time::Instant) -> Option<std::time::Duration> {
        self.notice_lock.next_release_in(now)
    }

    pub(crate) fn begin_admission_turn(&self, message_id: String, turn: TurnId) -> bool {
        let mut admission = self
            .admission_turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let cancelled = self
            .cancelled_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if cancelled.contains(&message_id) {
            return false;
        }
        *admission = Some(TurnAdmission {
            message_id,
            turn,
            stop: None,
            progressed: false,
            cancelled: false,
        });
        true
    }
    pub(crate) fn mark_admission_progressed(&self, message_id: &str, turn: &TurnId) {
        let mut admission = self
            .admission_turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let cancelled = self
            .cancelled_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(admission) = admission
            .as_mut()
            .filter(|admission| admission.message_id == message_id && &admission.turn == turn)
            && !cancelled.contains(message_id)
        {
            admission.progressed = true;
        }
    }

    pub(crate) fn cancel_admission_turn(&self) -> Option<String> {
        let mut admission = self
            .admission_turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut cancelled = self
            .cancelled_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let admission = admission.as_mut()?;
        admission.cancelled = true;
        cancelled.insert(&admission.message_id);
        Some(admission.message_id.clone())
    }

    pub(crate) fn cancel_admission(&self, message_id: &str) {
        let mut admission = self
            .admission_turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut cancelled = self
            .cancelled_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(current) = admission
            .as_mut()
            .filter(|current| current.message_id == message_id)
        {
            current.cancelled = true;
        }
        cancelled.insert(message_id);
    }

    pub(crate) fn admission_is_cancelled(&self, message_id: &str) -> bool {
        self.cancelled_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(message_id)
    }

    pub(crate) fn finish_admission_turn(
        &self,
        turn: &TurnId,
        stop: &TurnStop,
    ) -> Option<AdmissionFinish> {
        let mut admission = self
            .admission_turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let cancelled = self
            .cancelled_admissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let finish = {
            let current = admission
                .as_mut()
                .filter(|admission| &admission.turn == turn)?;
            current.stop = Some(stop.clone());
            AdmissionFinish {
                message_id: current.message_id.clone(),
                terminal: current.progressed
                    || current.cancelled
                    || cancelled.contains(&current.message_id),
            }
        };
        if finish.terminal {
            admission.take();
        }
        Some(finish)
    }

    pub(crate) fn clear_admission_turn(&self, turn: &TurnId) {
        let mut admission = self
            .admission_turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if admission
            .as_ref()
            .is_some_and(|admission| &admission.turn == turn)
        {
            admission.take();
        }
    }

    pub(crate) fn admission_turn(&self, message_id: &str) -> Option<TurnAdmission> {
        self.admission_turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .filter(|admission| admission.message_id == message_id)
            .cloned()
    }

    pub(crate) fn set_current_turn(&self, turn: &TurnId) {
        let mut fence = self
            .turn_fence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        fence.current = Some(turn.clone());
        fence.terminal_error = None;
    }

    pub(crate) fn set_terminal_turn(&self, turn: &TurnId, stop: &TurnStop) {
        let mut fence = self
            .turn_fence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        fence.current = None;
        fence.terminal = Some(turn.clone());
        fence.terminal_error = match stop {
            TurnStop::Failed { message } => Some(message.clone()),
            TurnStop::Completed | TurnStop::Interrupted => None,
        };
    }

    pub(crate) fn seed_terminal_turn(&self, turn: &TurnId, stop: &TurnStop) {
        self.set_terminal_turn(turn, stop);
    }

    pub(crate) fn current_turn(&self) -> Option<TurnId> {
        self.turn_fence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .current
            .clone()
    }

    pub(crate) fn terminal_turn(&self) -> Option<TurnId> {
        self.turn_fence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .terminal
            .clone()
    }

    pub(crate) fn terminal_error(&self) -> Option<String> {
        self.turn_fence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .terminal_error
            .clone()
    }
    /// A turn (or its post-block) currently owns this agent: `start_turn`'s
    /// supervisor holds `turn_lock` for the whole lifecycle, so "running" ==
    /// "the lock is taken". Because refusal to start and `is_running` are the
    /// same condition, a racing submit can never land a message with no turn
    /// behind it — it takes the steer path instead and is drained by the
    /// turn's end-of-turn injection check.
    pub fn is_running(&self) -> bool {
        self.turn_lock.try_lock().is_err()
    }

    pub fn request_stop(&self) {
        self.turn_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.stop_requested
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn turn_generation(&self) -> u64 {
        self.turn_generation
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn invalidate_turn_generation(&self) {
        self.turn_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }

    pub fn stop_requested(&self) -> bool {
        self.stop_requested
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn clear_stop_request(&self) {
        self.stop_requested
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// The user interrupted the turn (`Session::interrupt`).
    pub(crate) fn note_user_interrupt(&self) {
        self.user_interrupted
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// The user wrote again: queued work may drive turns once more.
    pub(crate) fn clear_user_interrupt(&self) {
        self.user_interrupted
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether queued work may start a turn without the user: not after a
    /// user interrupt, unless the queue holds the user's own message.
    pub(crate) fn may_start_own_turn(&self) -> bool {
        !self
            .user_interrupted
            .load(std::sync::atomic::Ordering::SeqCst)
            || self.injections.has_user_admission()
    }

    pub(crate) fn reset_turn_usage(&self) {
        *self
            .turn_usage
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Usage::default();
        *self
            .stream_usage
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Usage::default();
        self.take_live_usage();
    }

    pub(crate) fn set_stream_usage(&self, usage: Usage) {
        *self
            .stream_usage
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = usage;
    }

    pub(crate) fn take_stream_usage(&self) -> Usage {
        std::mem::take(
            &mut *self
                .stream_usage
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }
    pub(crate) fn record_turn_usage(&self, usage: Usage) {
        let mut total = self
            .turn_usage
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *total += usage;
    }

    pub(crate) fn take_turn_usage(&self) -> Usage {
        let mut total = std::mem::take(
            &mut *self
                .turn_usage
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        total += self.take_stream_usage();
        total
    }
}
