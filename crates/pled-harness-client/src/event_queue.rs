//! Bounded client event delivery, overflow recovery and receiver shutdown.

mod coalesce;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use pled_harness_types::SessionId;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::{ClientEvent, ClientEventContext, lock};
pub(crate) use coalesce::{GlobalEventKey, global_event_key};
use coalesce::{can_merge_delta, merge_delta};

const EVENT_QUEUE_CAPACITY: usize = 1024;
const EVENT_QUEUE_LIMIT: usize = EVENT_QUEUE_CAPACITY - 2;
const EVENT_QUEUE_BYTE_LIMIT: usize = 16 * 1024 * 1024;
const EVENT_QUEUE_ADMISSION_LIMIT: usize = EVENT_QUEUE_BYTE_LIMIT - 64 * 1024;
const MAX_RESYNC_CONTEXTS: usize = 8;
const EVENT_QUEUE_SHRINK_CAPACITY: usize = 64;

#[derive(Debug)]
struct QueuedEvent {
    event: ClientEvent,
    bytes: usize,
}

#[derive(Debug)]
struct EventQueue {
    events: VecDeque<QueuedEvent>,
    queued_bytes: usize,
    resync_contexts: Vec<(ClientEventContext, u64)>,
    closed: bool,
    terminal: bool,
}

enum EventPushResult {
    Accepted,
    Dropped,
    Overflow,
    Closed,
}

struct ByteCountWriter(usize);

impl std::io::Write for ByteCountWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn serialized_len<T: serde::Serialize + ?Sized>(value: &T) -> Option<usize> {
    let mut counter = ByteCountWriter(0);
    serde_json::to_writer(&mut counter, value).ok()?;
    Some(counter.0)
}

fn client_event_bytes(event: &ClientEvent) -> usize {
    let context = event_context(event);
    // Conservative serialized size of (connection_epoch, session_epoch, session_id) without allocating.
    let context_bytes = 32usize.saturating_add(
        context
            .session
            .as_ref()
            .map_or(4, |s| s.as_str().len().saturating_add(2)),
    );
    let overhead = std::mem::size_of::<ClientEvent>()
        .saturating_add(std::mem::size_of::<ClientEventContext>());
    let payload_bytes = match event {
        ClientEvent::Connected {
            daemon_version,
            version_change,
            ..
        } => {
            let change_bytes = version_change.as_ref().map_or(4, |c| {
                c.daemon_version
                    .len()
                    .saturating_add(c.client_version.len())
                    .saturating_add(8)
            });
            Some(
                daemon_version
                    .len()
                    .saturating_add(16)
                    .saturating_add(change_bytes),
            )
        }
        ClientEvent::Disconnected { reason, .. } => Some(reason.len().saturating_add(2)),
        ClientEvent::Reconnecting { .. } => Some(16),
        ClientEvent::AttachFailed { attach, reason, .. } => {
            serialized_len(attach).map(|n| n.saturating_add(reason.len()).saturating_add(4))
        }
        ClientEvent::Snapshot { snapshot, .. } => serialized_len(snapshot.as_ref()),
        ClientEvent::ResyncNeeded { .. } => return context_bytes.saturating_add(overhead),
        ClientEvent::Event { event, .. } => match event {
            pled_harness_types::Event::TextDelta { agent, text, .. }
            | pled_harness_types::Event::ReasoningDelta { agent, text, .. }
            | pled_harness_types::Event::ToolOutput { agent, text, .. } => Some(
                agent
                    .as_str()
                    .len()
                    .saturating_add(text.len())
                    .saturating_add(64),
            ),
            pled_harness_types::Event::Toast { title, detail, .. } => Some(
                title
                    .len()
                    .saturating_add(detail.as_deref().map_or(4, str::len))
                    .saturating_add(48),
            ),
            pled_harness_types::Event::PluginToast { plugin, text }
            | pled_harness_types::Event::PluginStatus { plugin, text } => {
                Some(plugin.len().saturating_add(text.len()).saturating_add(40))
            }
            pled_harness_types::Event::VoiceTranscript {
                stream_id, text, ..
            } => Some(
                stream_id
                    .len()
                    .saturating_add(text.len())
                    .saturating_add(56),
            ),
            pled_harness_types::Event::VoiceError { stream_id, message } => Some(
                stream_id
                    .len()
                    .saturating_add(message.len())
                    .saturating_add(48),
            ),
            pled_harness_types::Event::Resync { reason } => Some(reason.len().saturating_add(32)),
            other => serialized_len(other).map(|n| n.saturating_add(24)),
        },
    };
    payload_bytes.map_or(EVENT_QUEUE_BYTE_LIMIT, |len| {
        len.saturating_add(context_bytes).saturating_add(overhead)
    })
}

impl EventQueue {
    fn new() -> Self {
        Self {
            events: VecDeque::new(),
            queued_bytes: 0,
            resync_contexts: Vec::new(),
            closed: false,
            terminal: false,
        }
    }

    fn maybe_shrink(&mut self) {
        if self.events.is_empty() && self.events.capacity() > EVENT_QUEUE_SHRINK_CAPACITY {
            self.events = VecDeque::new();
        }
    }

    fn push(&mut self, event: ClientEvent, resync_seq: Option<u64>) -> EventPushResult {
        if self.closed {
            return EventPushResult::Closed;
        }
        if matches!(&event, ClientEvent::Connected { .. }) {
            self.resync_contexts.clear();
            self.retain_events(|queued| !matches!(&queued.event, ClientEvent::ResyncNeeded { .. }));
        }
        if matches!(&event, ClientEvent::ResyncNeeded { .. }) {
            let context = event_context(&event);
            return if self.mark_resync(context, resync_seq.unwrap_or(0)) {
                EventPushResult::Accepted
            } else {
                EventPushResult::Overflow
            };
        }
        if is_lossy_client_event(&event) {
            let (context, seq) = match &event {
                ClientEvent::Event { context, seq, .. } => (context.clone(), *seq),
                _ => return EventPushResult::Overflow,
            };
            if let Some((_, floor)) = self
                .resync_contexts
                .iter_mut()
                .find(|(queued_context, _)| queued_context == &context)
            {
                *floor = (*floor).max(seq);
                return EventPushResult::Dropped;
            }
            let bytes = client_event_bytes(&event);
            let mergeable = self
                .events
                .back()
                .is_some_and(|queued| can_merge_delta(&queued.event, &event))
                && self.queued_bytes.saturating_add(bytes) <= EVENT_QUEUE_BYTE_LIMIT;
            if mergeable {
                let (previous_bytes, merged_bytes) = {
                    let Some(queued) = self.events.back_mut() else {
                        return EventPushResult::Overflow;
                    };
                    let previous_bytes = queued.bytes;
                    merge_delta(&mut queued.event, &event);
                    queued.bytes = client_event_bytes(&queued.event);
                    (previous_bytes, queued.bytes)
                };
                self.queued_bytes = if merged_bytes >= previous_bytes {
                    self.queued_bytes
                        .saturating_add(merged_bytes - previous_bytes)
                } else {
                    self.queued_bytes
                        .saturating_sub(previous_bytes - merged_bytes)
                };
                return if self.queued_bytes <= EVENT_QUEUE_BYTE_LIMIT {
                    EventPushResult::Accepted
                } else {
                    EventPushResult::Overflow
                };
            }
            if self.events.len() < EVENT_QUEUE_LIMIT
                && self.queued_bytes.saturating_add(bytes) <= EVENT_QUEUE_ADMISSION_LIMIT
            {
                self.events.push_back(QueuedEvent { event, bytes });
                self.queued_bytes = self.queued_bytes.saturating_add(bytes);
                return EventPushResult::Accepted;
            }
            return if self.mark_resync(context, seq) {
                EventPushResult::Dropped
            } else {
                EventPushResult::Overflow
            };
        }
        let bytes = client_event_bytes(&event);
        if let ClientEvent::Event { event: inner, .. } = &event
            && let Some(key) = global_event_key(inner)
            && let Some(index) = self.events.iter().position(|queued| {
                matches!(
                    &queued.event,
                    ClientEvent::Event { event: queued, .. } if global_event_key(queued).as_ref() == Some(&key)
                )
            })
        {
            let previous_bytes = self.events[index].bytes;
            if self
                .queued_bytes
                .saturating_sub(previous_bytes)
                .saturating_add(bytes)
                > EVENT_QUEUE_BYTE_LIMIT
            {
                return EventPushResult::Overflow;
            }
            let _ = self.remove_at(index);
            self.events.push_back(QueuedEvent { event, bytes });
            self.queued_bytes = self
                .queued_bytes
                .saturating_add(bytes);
            return EventPushResult::Accepted;
        }
        if self.events.len() < EVENT_QUEUE_LIMIT
            && self.queued_bytes.saturating_add(bytes) <= EVENT_QUEUE_ADMISSION_LIMIT
        {
            self.events.push_back(QueuedEvent { event, bytes });
            self.queued_bytes = self.queued_bytes.saturating_add(bytes);
            return EventPushResult::Accepted;
        }
        while self.events.len() >= EVENT_QUEUE_CAPACITY
            || self.queued_bytes.saturating_add(bytes) > EVENT_QUEUE_BYTE_LIMIT
        {
            let Some(index) = self
                .events
                .iter()
                .position(|queued| is_lossy_client_event(&queued.event))
            else {
                return EventPushResult::Overflow;
            };
            let _ = self.remove_at(index);
        }
        self.events.push_back(QueuedEvent { event, bytes });
        self.queued_bytes = self.queued_bytes.saturating_add(bytes);
        EventPushResult::Accepted
    }

    fn remove_at(&mut self, index: usize) -> Option<QueuedEvent> {
        let removed = self.events.remove(index)?;
        self.queued_bytes = self.queued_bytes.saturating_sub(removed.bytes);
        self.maybe_shrink();
        Some(removed)
    }

    fn retain_events(&mut self, mut keep: impl FnMut(&QueuedEvent) -> bool) {
        let mut queued_bytes: usize = 0;
        self.events.retain_mut(|queued| {
            if keep(queued) {
                queued_bytes = queued_bytes.saturating_add(queued.bytes);
                true
            } else {
                false
            }
        });
        self.queued_bytes = queued_bytes;
        self.maybe_shrink();
    }

    fn mark_resync(&mut self, context: ClientEventContext, seq: u64) -> bool {
        if let Some((_, floor)) = self
            .resync_contexts
            .iter_mut()
            .find(|(queued_context, _)| queued_context == &context)
        {
            *floor = (*floor).max(seq);
            return true;
        }
        if self.resync_contexts.len() >= MAX_RESYNC_CONTEXTS {
            return false;
        }
        let event = ClientEvent::ResyncNeeded {
            context: context.clone(),
        };
        let bytes = client_event_bytes(&event);
        while self.events.len() >= EVENT_QUEUE_CAPACITY
            || self.queued_bytes.saturating_add(bytes) > EVENT_QUEUE_BYTE_LIMIT
        {
            let Some(index) = self
                .events
                .iter()
                .position(|queued| is_lossy_client_event(&queued.event))
            else {
                return false;
            };
            let _ = self.remove_at(index);
        }
        self.events.push_back(QueuedEvent { event, bytes });
        self.queued_bytes = self.queued_bytes.saturating_add(bytes);
        self.resync_contexts.push((context, seq));
        true
    }

    fn snapshot_applied(&mut self, session: &SessionId, seq: u64) {
        let live_resync_contexts = self
            .resync_contexts
            .iter()
            .filter(|(context, floor)| context.session.as_ref() == Some(session) && *floor > seq)
            .map(|(context, _)| context.clone())
            .collect::<Vec<_>>();
        self.retain_events(|queued| match &queued.event {
            ClientEvent::ResyncNeeded { context } if context.session.as_ref() == Some(session) => {
                live_resync_contexts.contains(context)
            }
            ClientEvent::Event {
                context,
                seq: event_seq,
                event,
            } => event.is_global() || context.session.as_ref() != Some(session) || *event_seq > seq,
            _ => true,
        });
        self.resync_contexts
            .retain(|(context, floor)| context.session.as_ref() != Some(session) || *floor > seq);
    }

    fn force_terminal(&mut self, event: ClientEvent) {
        if self.terminal {
            return;
        }
        let bytes = client_event_bytes(&event);
        while self.events.len() >= EVENT_QUEUE_CAPACITY
            || self.queued_bytes.saturating_add(bytes) > EVENT_QUEUE_BYTE_LIMIT
        {
            let index = self
                .events
                .iter()
                .position(|queued| is_lossy_client_event(&queued.event))
                .unwrap_or(0);
            let _ = self.remove_at(index);
        }
        self.events.push_back(QueuedEvent { event, bytes });
        self.queued_bytes = self.queued_bytes.saturating_add(bytes);
        self.terminal = true;
        self.closed = true;
    }

    fn close(&mut self) {
        self.closed = true;
    }
}

fn is_lossy_client_event(event: &ClientEvent) -> bool {
    matches!(event, ClientEvent::Event { event, .. } if event.is_lossy_delta())
}

fn event_context(event: &ClientEvent) -> ClientEventContext {
    match event {
        ClientEvent::Connected { context, .. }
        | ClientEvent::Disconnected { context, .. }
        | ClientEvent::Reconnecting { context, .. }
        | ClientEvent::AttachFailed { context, .. }
        | ClientEvent::Snapshot { context, .. }
        | ClientEvent::ResyncNeeded { context }
        | ClientEvent::Event { context, .. } => context.clone(),
    }
}

#[derive(Clone)]
pub(crate) struct EventSink {
    queue: Arc<Mutex<EventQueue>>,
    notify: Arc<Notify>,
    cancel_token: CancellationToken,
}

impl EventSink {
    pub(crate) fn channel(cancel_token: CancellationToken) -> (Self, EventReceiver) {
        let queue = Arc::new(Mutex::new(EventQueue::new()));
        let notify = Arc::new(Notify::new());
        let receiver_cancel = cancel_token.clone();
        (
            Self {
                queue: queue.clone(),
                notify: notify.clone(),
                cancel_token,
            },
            EventReceiver {
                queue,
                notify,
                cancel_token: receiver_cancel,
            },
        )
    }

    pub(crate) fn emit(&self, event: ClientEvent) -> bool {
        self.emit_with_resync(event, None)
    }

    pub(crate) fn emit_resync(
        &self,
        context: ClientEventContext,
        current_seq: Option<u64>,
    ) -> bool {
        self.emit_with_resync(ClientEvent::ResyncNeeded { context }, current_seq)
    }

    fn emit_with_resync(&self, event: ClientEvent, resync_seq: Option<u64>) -> bool {
        if self.cancel_token.is_cancelled() {
            return true;
        }
        let context = event_context(&event);
        let result = lock(&self.queue).push(event, resync_seq);
        match result {
            EventPushResult::Accepted | EventPushResult::Dropped => {
                self.notify.notify_one();
                true
            }
            EventPushResult::Overflow => {
                lock(&self.queue).force_terminal(ClientEvent::Disconnected {
                    context,
                    reason: "client event queue overflow".into(),
                });
                self.notify.notify_waiters();
                false
            }
            EventPushResult::Closed => false,
        }
    }

    pub(crate) fn terminate(&self, event: ClientEvent) {
        if self.cancel_token.is_cancelled() {
            return;
        }
        lock(&self.queue).force_terminal(event);
        self.notify.notify_waiters();
    }

    pub(crate) fn snapshot_applied(&self, session: &SessionId, seq: u64) {
        lock(&self.queue).snapshot_applied(session, seq);
    }

    pub(crate) fn is_closed(&self) -> bool {
        lock(&self.queue).closed
    }
}

#[derive(Debug)]
pub struct EventReceiver {
    queue: Arc<Mutex<EventQueue>>,
    notify: Arc<Notify>,
    cancel_token: CancellationToken,
}

impl EventReceiver {
    pub async fn recv(&mut self) -> Option<ClientEvent> {
        loop {
            let notified = self.notify.notified();
            let next = {
                let mut queue = lock(&self.queue);
                match queue.events.pop_front() {
                    Some(queued) => {
                        queue.queued_bytes = queue.queued_bytes.saturating_sub(queued.bytes);
                        queue.maybe_shrink();
                        Some(Some(queued.event))
                    }
                    None if queue.closed => Some(None),
                    None => None,
                }
            };
            if let Some(event) = next {
                return event;
            }
            tokio::select! {
                _ = self.cancel_token.cancelled() => return None,
                _ = notified => {}
            }
        }
    }

    pub fn try_recv(&mut self) -> Option<ClientEvent> {
        let mut queue = lock(&self.queue);
        let queued = queue.events.pop_front()?;
        queue.queued_bytes = queue.queued_bytes.saturating_sub(queued.bytes);
        queue.maybe_shrink();
        Some(queued.event)
    }
}

impl Drop for EventReceiver {
    fn drop(&mut self) {
        lock(&self.queue).close();
    }
}

#[cfg(test)]
#[path = "event_queue_tests.rs"]
mod event_queue_tests;
