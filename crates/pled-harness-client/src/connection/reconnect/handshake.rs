//! Deadline-bound handshake exchanges and buffering of interleaved events.

use std::collections::VecDeque;
use std::future::Future;

use pled_harness_types::{AttachEnvelope, Envelope, Event, PROTOCOL_VERSION, Reply, ServerMessage};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::io::{NdjsonLineError, line_overflow_message, read_ndjson_line};
use crate::connection::transport::{Reader, Writer};
use crate::{ClientError, GlobalEventKey, global_event_key};

const HANDSHAKE_EVENT_CAPACITY: usize = 128;
const HANDSHAKE_EVENT_BYTE_LIMIT: usize = 16 * 1024 * 1024;

pub(in crate::connection) enum HandshakeError {
    Cancelled,
    Timeout,
    Closed,
    Io(std::io::Error),
    Json(serde_json::Error),
    Daemon(String),
    Protocol { daemon: u32 },
    EventBufferOverflow,
    LineOverflow,
    Unexpected,
}

pub(in crate::connection) enum BufferedServerEvent {
    Event { seq: u64, event: Box<Event> },
    Resync { current_seq: Option<u64> },
}

#[derive(Default)]
pub(in crate::connection) struct BufferedEvents {
    events: VecDeque<BufferedServerEvent>,
    queued_bytes: usize,
    resync_needed: bool,
    resync_seq: Option<u64>,
    overflowed: bool,
}

fn buffered_event_bytes(event: &BufferedServerEvent) -> usize {
    let serialized = match event {
        BufferedServerEvent::Event { seq, event } => serde_json::to_vec(&(seq, event.as_ref())),
        BufferedServerEvent::Resync { .. } => return std::mem::size_of::<BufferedServerEvent>(),
    };
    serialized.map_or(HANDSHAKE_EVENT_BYTE_LIMIT, |bytes| {
        bytes
            .len()
            .saturating_add(std::mem::size_of::<BufferedServerEvent>())
    })
}

fn buffered_global_key(event: &BufferedServerEvent) -> Option<GlobalEventKey> {
    match event {
        BufferedServerEvent::Event { event, .. } => global_event_key(event.as_ref()),
        BufferedServerEvent::Resync { .. } => None,
    }
}

impl BufferedEvents {
    fn push(&mut self, event: BufferedServerEvent) -> bool {
        match &event {
            BufferedServerEvent::Resync { current_seq } => {
                self.mark_resync(*current_seq);
                true
            }
            BufferedServerEvent::Event { event, .. } if !event.is_global() => {
                self.mark_resync(None);
                true
            }
            BufferedServerEvent::Event { .. } => {
                let bytes = buffered_event_bytes(&event);
                if let Some(key) = buffered_global_key(&event)
                    && let Some(index) = self
                        .events
                        .iter()
                        .position(|queued| buffered_global_key(queued).as_ref() == Some(&key))
                {
                    let previous_bytes = buffered_event_bytes(&self.events[index]);
                    if self
                        .queued_bytes
                        .saturating_sub(previous_bytes)
                        .saturating_add(bytes)
                        > HANDSHAKE_EVENT_BYTE_LIMIT
                    {
                        self.overflowed = true;
                        return false;
                    }
                    if let Some(removed) = self.events.remove(index) {
                        self.queued_bytes = self
                            .queued_bytes
                            .saturating_sub(buffered_event_bytes(&removed));
                    }
                }
                if self.events.len() >= HANDSHAKE_EVENT_CAPACITY
                    || self.queued_bytes.saturating_add(bytes) > HANDSHAKE_EVENT_BYTE_LIMIT
                {
                    self.overflowed = true;
                    return false;
                }
                self.events.push_back(event);
                self.queued_bytes = self.queued_bytes.saturating_add(bytes);
                true
            }
        }
    }

    pub(super) fn merge(&mut self, other: Self) {
        self.overflowed |= other.overflowed;
        if other.resync_needed {
            self.resync_needed = true;
            self.resync_seq = match (self.resync_seq, other.resync_seq) {
                (_, None) => None,
                (None, Some(seq)) => Some(seq),
                (Some(current), Some(seq)) => Some(current.max(seq)),
            };
        }
        for event in other.events {
            if !self.push(event) {
                break;
            }
        }
    }

    fn mark_resync(&mut self, current_seq: Option<u64>) {
        self.resync_needed = true;
        self.resync_seq = match (self.resync_seq, current_seq) {
            (_, None) => None,
            (None, Some(seq)) => Some(seq),
            (Some(current), Some(seq)) => Some(current.max(seq)),
        };
    }

    pub(in crate::connection) fn overflowed(&self) -> bool {
        self.overflowed
    }

    pub(in crate::connection) fn into_events(self) -> VecDeque<BufferedServerEvent> {
        self.events
    }

    pub(super) fn into_parts(self) -> (VecDeque<BufferedServerEvent>, bool, Option<u64>, bool) {
        (
            self.events,
            self.resync_needed,
            self.resync_seq,
            self.overflowed,
        )
    }
}

pub(in crate::connection) struct HandshakeFailure {
    pub(in crate::connection) kind: HandshakeError,
    pub(super) events: BufferedEvents,
}

impl HandshakeFailure {
    pub(super) fn new(kind: HandshakeError, events: BufferedEvents) -> Self {
        Self { kind, events }
    }
}

pub(in crate::connection) fn client_error(error: HandshakeError) -> ClientError {
    match error {
        HandshakeError::Cancelled | HandshakeError::Closed => ClientError::Disconnected,
        HandshakeError::Timeout => ClientError::HandshakeTimeout("hello"),
        HandshakeError::Io(error) => ClientError::Io(error),
        HandshakeError::Json(error) => ClientError::Json(error),
        HandshakeError::Daemon(message) => ClientError::Daemon(message),
        HandshakeError::Protocol { daemon } => ClientError::Protocol {
            daemon,
            client: PROTOCOL_VERSION,
        },
        HandshakeError::EventBufferOverflow => ClientError::UnexpectedReply {
            request: "handshake".into(),
            reply: "event buffer overflow".into(),
        },
        HandshakeError::LineOverflow => ClientError::UnexpectedReply {
            request: "handshake".into(),
            reply: line_overflow_message(),
        },
        HandshakeError::Unexpected => ClientError::UnexpectedReply {
            request: "hello".into(),
            reply: "unexpected server message".into(),
        },
    }
}

pub(super) fn is_terminal_handshake_error(error: &HandshakeError) -> bool {
    matches!(
        error,
        HandshakeError::Json(_)
            | HandshakeError::Daemon(_)
            | HandshakeError::Protocol { .. }
            | HandshakeError::EventBufferOverflow
            | HandshakeError::LineOverflow
            | HandshakeError::Unexpected
    )
}

pub(in crate::connection) async fn write_handshake(
    write_half: &mut Writer,
    envelope: &Envelope,
    timeout: std::time::Duration,
    cancel_token: &CancellationToken,
) -> Result<(), HandshakeError> {
    let mut line = serde_json::to_string(envelope).map_err(HandshakeError::Json)?;
    line.push('\n');
    write_serialized_handshake(write_half, &line, timeout, cancel_token).await
}

pub(super) async fn write_attach_handshake(
    write_half: &mut Writer,
    envelope: &AttachEnvelope,
    timeout: std::time::Duration,
    cancel_token: &CancellationToken,
) -> Result<(), HandshakeError> {
    let mut line = serde_json::to_string(envelope).map_err(HandshakeError::Json)?;
    line.push('\n');
    write_serialized_handshake(write_half, &line, timeout, cancel_token).await
}

async fn write_serialized_handshake(
    write_half: &mut Writer,
    line: &str,
    timeout: std::time::Duration,
    cancel_token: &CancellationToken,
) -> Result<(), HandshakeError> {
    let deadline = tokio::time::Instant::now() + timeout;
    io_with_deadline(
        deadline,
        cancel_token,
        write_half.write_all(line.as_bytes()),
    )
    .await?;
    io_with_deadline(deadline, cancel_token, write_half.flush()).await
}

pub(in crate::connection) async fn read_reply_handshake(
    reader: &mut Reader,
    expected_id: u64,
    timeout: std::time::Duration,
    cancel_token: &CancellationToken,
) -> Result<(Reply, BufferedEvents), HandshakeFailure> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut events = BufferedEvents::default();
    let mut line = Vec::new();
    loop {
        let read = tokio::select! {
            _ = cancel_token.cancelled() => {
                return Err(HandshakeFailure::new(HandshakeError::Cancelled, events));
            }
            result = tokio::time::timeout_at(deadline, read_ndjson_line(reader, &mut line)) => {
                match result {
                    Ok(Ok(0)) => {
                        return Err(HandshakeFailure::new(HandshakeError::Closed, events));
                    }
                    Ok(Ok(read)) => read,
                    Ok(Err(NdjsonLineError::Io(error))) => {
                        return Err(HandshakeFailure::new(HandshakeError::Io(error), events));
                    }
                    Ok(Err(NdjsonLineError::Overflow)) => {
                        return Err(HandshakeFailure::new(HandshakeError::LineOverflow, events));
                    }
                    Err(_) => {
                        return Err(HandshakeFailure::new(HandshakeError::Timeout, events));
                    }
                }
            }
        };
        if read == 0 {
            return Err(HandshakeFailure::new(HandshakeError::Closed, events));
        }
        if line.iter().all(|byte| byte.is_ascii_whitespace()) {
            continue;
        }
        let message = match serde_json::from_slice::<ServerMessage>(&line) {
            Ok(message) => message,
            Err(error) => {
                return Err(HandshakeFailure::new(HandshakeError::Json(error), events));
            }
        };
        match message {
            ServerMessage::Reply { id, reply } if id == expected_id => {
                return Ok((reply, events));
            }
            ServerMessage::Reply { .. } => {
                return Err(HandshakeFailure::new(HandshakeError::Unexpected, events));
            }
            ServerMessage::Event { seq, event } => {
                if !events.push(BufferedServerEvent::Event {
                    seq,
                    event: Box::new(event),
                }) {
                    return Err(HandshakeFailure::new(
                        HandshakeError::EventBufferOverflow,
                        events,
                    ));
                }
            }
            ServerMessage::Resync { current_seq } => {
                events.push(BufferedServerEvent::Resync { current_seq });
            }
        }
    }
}

async fn io_with_deadline<F>(
    deadline: tokio::time::Instant,
    cancel_token: &CancellationToken,
    future: F,
) -> Result<(), HandshakeError>
where
    F: Future<Output = std::io::Result<()>>,
{
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    tokio::select! {
        _ = cancel_token.cancelled() => Err(HandshakeError::Cancelled),
        result = tokio::time::timeout(remaining, future) => match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(HandshakeError::Io(error)),
            Err(_) => Err(HandshakeError::Timeout),
        },
    }
}

#[cfg(test)]
#[path = "handshake_tests.rs"]
mod handshake_tests;
