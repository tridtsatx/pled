//! Bounded session-event buffering, deduplication, and coalescing.

use std::io::{self, Write};

use pled_harness_client::ClientEventContext;
use pled_harness_types::{Event, SessionId};

use super::SessionState;
use crate::state::transcript::TranscriptRender;

const SESSION_EVENT_BUFFER_CAP: usize = 1024;
const SESSION_EVENT_BUFFER_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct BufferedEventKey {
    connection_epoch: u64,
    session_epoch: u64,
    session: Option<SessionId>,
    seq: u64,
}

impl BufferedEventKey {
    fn new(context: &ClientEventContext, seq: u64) -> Self {
        Self {
            connection_epoch: context.connection_epoch,
            session_epoch: context.session_epoch,
            session: context.session.clone(),
            seq,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BufferedSessionEvent {
    pub(crate) context: ClientEventContext,
    pub(crate) first_seq: u64,
    pub(crate) seq: u64,
    pub(crate) event: Option<Event>,
    pub(crate) bytes: usize,
}

#[derive(Default)]
struct EventByteCounter {
    bytes: usize,
}

impl Write for EventByteCounter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes = self.bytes.saturating_add(bytes.len());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn buffered_event_bytes(context: &ClientEventContext, event: Option<&Event>) -> usize {
    let mut counter = EventByteCounter::default();
    if let Some(event) = event
        && serde_json::to_writer(&mut counter, event).is_err()
    {
        return usize::MAX;
    }
    counter
        .bytes
        .saturating_add(std::mem::size_of::<BufferedSessionEvent>())
        .saturating_add(std::mem::size_of::<ClientEventContext>())
        .saturating_add(context.session.as_ref().map_or(0, |id| id.as_str().len()))
}

fn coalesce_buffered_event(existing: &Event, incoming: Event) -> Option<Event> {
    match (existing, incoming) {
        (
            Event::TextDelta {
                agent,
                item_seq,
                text: old_text,
            },
            Event::TextDelta {
                agent: new_agent,
                item_seq: new_item_seq,
                text: new_text,
            },
        ) if agent == &new_agent && *item_seq == new_item_seq => {
            let mut text = old_text.clone();
            text.push_str(&new_text);
            Some(Event::TextDelta {
                agent: new_agent,
                item_seq: new_item_seq,
                text,
            })
        }
        (
            Event::ReasoningDelta {
                agent,
                item_seq,
                text: old_text,
            },
            Event::ReasoningDelta {
                agent: new_agent,
                item_seq: new_item_seq,
                text: new_text,
            },
        ) if agent == &new_agent && *item_seq == new_item_seq => {
            let mut text = old_text.clone();
            text.push_str(&new_text);
            Some(Event::ReasoningDelta {
                agent: new_agent,
                item_seq: new_item_seq,
                text,
            })
        }
        (Event::ItemAdded(old) | Event::ItemUpdated(old), Event::ItemUpdated(item))
            if old.agent == item.agent && old.seq == item.seq =>
        {
            Some(Event::ItemUpdated(item))
        }
        (Event::AgentAdded(old) | Event::AgentUpdated(old), Event::AgentUpdated(info))
            if old.id == info.id =>
        {
            Some(Event::AgentUpdated(info))
        }
        (Event::TaskAdded(old) | Event::TaskUpdated(old), Event::TaskUpdated(info))
            if old.id == info.id =>
        {
            Some(Event::TaskUpdated(info))
        }
        (Event::PlanUpdated(_), Event::PlanUpdated(plan)) => Some(Event::PlanUpdated(plan)),
        (Event::UsageUpdated(_), Event::UsageUpdated(usage)) => Some(Event::UsageUpdated(usage)),
        (Event::SessionUpdated(_), Event::SessionUpdated(meta)) => {
            Some(Event::SessionUpdated(meta))
        }
        _ => None,
    }
}

impl<T: TranscriptRender, D> SessionState<T, D> {
    fn discard_oldest_buffered_event(&mut self) {
        if let Some(buffered) = self.buffered_events.pop_front() {
            self.buffered_event_keys
                .remove(&BufferedEventKey::new(&buffered.context, buffered.seq));
            self.buffered_event_bytes = self.buffered_event_bytes.saturating_sub(buffered.bytes);
            self.buffered_events_overflowed = true;
        }
    }

    fn reserve_buffered_event(&mut self, bytes: usize) -> bool {
        if bytes > SESSION_EVENT_BUFFER_BYTES {
            self.buffered_events_overflowed = true;
            return false;
        }
        while self.buffered_events.len() >= SESSION_EVENT_BUFFER_CAP
            || self.buffered_event_bytes > SESSION_EVENT_BUFFER_BYTES.saturating_sub(bytes)
        {
            if self.buffered_events.is_empty() {
                self.buffered_events_overflowed = true;
                return false;
            }
            self.discard_oldest_buffered_event();
        }
        true
    }

    pub fn buffer_event(&mut self, context: ClientEventContext, seq: u64, event: Event) -> bool {
        let key = BufferedEventKey::new(&context, seq);
        if !self.buffered_event_keys.insert(key.clone()) {
            return false;
        }
        let bytes = buffered_event_bytes(&context, Some(&event));
        let coalesced = self.buffered_events.back().and_then(|buffered| {
            if buffered.context != context || buffered.seq != seq.wrapping_sub(1) {
                return None;
            }
            let existing = buffered.event.as_ref()?;
            coalesce_buffered_event(existing, event.clone()).map(|merged| {
                (
                    buffered.seq,
                    buffered.bytes,
                    merged.clone(),
                    buffered_event_bytes(&context, Some(&merged)),
                )
            })
        });
        if let Some((old_seq, old_bytes, merged, merged_bytes)) = coalesced
            && merged_bytes <= SESSION_EVENT_BUFFER_BYTES
        {
            let old_key = BufferedEventKey::new(&context, old_seq);
            self.buffered_event_keys.remove(&old_key);
            self.buffered_event_keys.insert(key);
            if let Some(buffered) = self.buffered_events.back_mut() {
                buffered.seq = seq;
                buffered.event = Some(merged);
                buffered.bytes = merged_bytes;
            }
            self.buffered_event_bytes = self
                .buffered_event_bytes
                .saturating_sub(old_bytes)
                .saturating_add(merged_bytes);
            while self.buffered_event_bytes > SESSION_EVENT_BUFFER_BYTES
                && self.buffered_events.len() > 1
            {
                self.discard_oldest_buffered_event();
            }
            return true;
        }
        if !self.reserve_buffered_event(bytes) {
            self.buffered_event_keys.remove(&key);
            return false;
        }
        self.buffered_event_bytes = self.buffered_event_bytes.saturating_add(bytes);
        self.buffered_events.push_back(BufferedSessionEvent {
            context,
            first_seq: seq,
            seq,
            event: Some(event),
            bytes,
        });
        true
    }

    pub(crate) fn buffer_filtered_event(&mut self, context: ClientEventContext, seq: u64) -> bool {
        let key = BufferedEventKey::new(&context, seq);
        if !self.buffered_event_keys.insert(key.clone()) {
            return false;
        }
        let old_filtered_seq = self
            .buffered_events
            .back()
            .filter(|buffered| {
                buffered.context == context
                    && buffered.seq == seq.wrapping_sub(1)
                    && buffered.event.is_none()
            })
            .map(|buffered| buffered.seq);
        if let Some(old_seq) = old_filtered_seq {
            if let Some(buffered) = self.buffered_events.back_mut() {
                buffered.seq = seq;
            }
            self.buffered_event_keys
                .remove(&BufferedEventKey::new(&context, old_seq));
            return true;
        }
        let bytes = buffered_event_bytes(&context, None);
        if !self.reserve_buffered_event(bytes) {
            self.buffered_event_keys.remove(&key);
            return false;
        }
        self.buffered_event_bytes = self.buffered_event_bytes.saturating_add(bytes);
        self.buffered_events.push_back(BufferedSessionEvent {
            context,
            first_seq: seq,
            seq,
            event: None,
            bytes,
        });
        true
    }

    pub(crate) fn take_buffered_events(&mut self) -> (Vec<BufferedSessionEvent>, bool) {
        let events = self.buffered_events.drain(..).collect();
        self.buffered_event_keys.clear();
        self.buffered_event_bytes = 0;
        (events, std::mem::take(&mut self.buffered_events_overflowed))
    }

    pub fn clear_buffered_events(&mut self) {
        self.buffered_events.clear();
        self.buffered_event_keys.clear();
        self.buffered_event_bytes = 0;
        self.buffered_events_overflowed = false;
    }

    pub fn buffered_event_count(&self) -> usize {
        self.buffered_events.len()
    }

    pub fn buffered_event_bytes(&self) -> usize {
        self.buffered_event_bytes
    }
}
