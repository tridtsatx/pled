//! Queued prompts are session-owned; the composer and its history belong to the GUI.

use std::collections::VecDeque;

use pled_harness_i18n::t;
use pled_harness_types::{SessionId, ToastLevel};

use super::{ClientState, Connection, TranscriptRender};

pub const PROMPT_QUEUE_CAP: usize = 16;
pub const HISTORY_CAP: usize = 500;
const STASHED_QUEUE_CAP: usize = 9;

#[derive(Default)]
pub struct InputState {
    pub prompt_queue: VecDeque<String>,
}

impl InputState {
    pub fn queue_push(&mut self, text: String) -> bool {
        if self.prompt_queue.len() >= PROMPT_QUEUE_CAP {
            return false;
        }
        self.prompt_queue.push_back(text);
        true
    }

    pub fn queue_pop_back(&mut self) -> Option<String> {
        self.prompt_queue.pop_back()
    }
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    pub fn leave_session(&mut self) {
        if !self.input.prompt_queue.is_empty()
            && let Some(meta) = &self.session.meta
        {
            let session = meta.id.clone();
            let queue = std::mem::take(&mut self.session.input.prompt_queue);
            self.stashed_queues.retain(|(id, _)| *id != session);
            if self.stashed_queues.len() >= STASHED_QUEUE_CAP
                && let Some((_, dropped)) = self.stashed_queues.pop_front()
            {
                self.push_toast(
                    ToastLevel::Warn,
                    t!("app-slots-dropped-queue-title", count = dropped.len()),
                    Some(t!("app-slots-dropped-queue-detail")),
                    std::time::Instant::now(),
                );
            }
            self.stashed_queues.push_back((session, queue));
        }
        self.session.reset(self.config.ui.transcript_cells);
        self.cancel_global_refresh();
        self.reconnect_snapshot_pending = false;
        self.event_session_epoch = 0;
        self.awaiting_snapshot = true;
        self.snapshot_rebase_allowed = false;
        self.pending_attach = None;
        self.attach_in_flight = false;
        self.connection = Connection::Connecting;
    }

    /// Restore earlier prompts before anything queued while the attach was in flight.
    pub(crate) fn restore_stashed_queue(&mut self, session: &SessionId) {
        if let Some(index) = self.stashed_queues.iter().position(|(id, _)| id == session)
            && let Some((_, queue)) = self.stashed_queues.remove(index)
        {
            let later = std::mem::replace(&mut self.session.input.prompt_queue, queue);
            for text in later {
                if !self.session.input.queue_push(text) {
                    self.push_toast(
                        ToastLevel::Warn,
                        t!("app-slots-queue-full"),
                        None,
                        std::time::Instant::now(),
                    );
                }
            }
        }
    }
}
