//! Queued prompts are session-owned; the composer and its history belong to the GUI.

use std::collections::VecDeque;

use pled_harness_i18n::t;
use pled_harness_types::{Attachment, FileAttachment, ImageSource, Request, SessionId, ToastLevel};

use super::{ClientState, Connection, TranscriptRender};

pub const PROMPT_QUEUE_CAP: usize = 16;
pub const HISTORY_CAP: usize = 500;
const STASHED_QUEUE_CAP: usize = 9;

/// A user message the prompt gate held back. It keeps everything the
/// `Request::UserMessage` carried, not just the text, so pasted images and attached
/// files survive the wait.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueuedPrompt {
    pub text: String,
    pub images: Vec<ImageSource>,
    pub message_id: Option<String>,
    pub attachments: Vec<Attachment>,
    pub files: Vec<FileAttachment>,
}

impl QueuedPrompt {
    /// `None` for anything but a `Request::UserMessage`.
    pub fn from_request(request: Request) -> Option<Self> {
        let Request::UserMessage {
            text,
            images,
            message_id,
            attachments,
            files,
        } = request
        else {
            return None;
        };
        Some(Self {
            text,
            images,
            message_id,
            attachments,
            files,
        })
    }

    pub fn into_request(self) -> Request {
        Request::UserMessage {
            text: self.text,
            images: self.images,
            message_id: self.message_id,
            attachments: self.attachments,
            files: self.files,
        }
    }

    pub fn has_images(&self) -> bool {
        !self.images.is_empty() || !self.attachments.is_empty()
    }

    /// Whether the message attaches files or folders.
    pub fn has_files(&self) -> bool {
        !self.files.is_empty()
    }
}

impl From<String> for QueuedPrompt {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

impl From<&str> for QueuedPrompt {
    fn from(text: &str) -> Self {
        Self::from(text.to_owned())
    }
}

#[derive(Default)]
pub struct InputState {
    pub prompt_queue: VecDeque<QueuedPrompt>,
}

impl InputState {
    pub fn queue_push(&mut self, prompt: QueuedPrompt) -> bool {
        if self.prompt_queue.len() >= PROMPT_QUEUE_CAP {
            return false;
        }
        self.prompt_queue.push_back(prompt);
        true
    }

    pub fn queue_pop_back(&mut self) -> Option<QueuedPrompt> {
        self.prompt_queue.pop_back()
    }

    pub fn queue_pop_front(&mut self) -> Option<QueuedPrompt> {
        self.prompt_queue.pop_front()
    }

    pub fn queue_push_front(&mut self, prompt: QueuedPrompt) -> bool {
        if self.prompt_queue.len() >= PROMPT_QUEUE_CAP {
            return false;
        }
        self.prompt_queue.push_front(prompt);
        true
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
            for prompt in later {
                if !self.session.input.queue_push(prompt) {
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
