//! Replacement keys for global events and merging of adjacent session deltas.

use pled_harness_types::{Event, SessionId};

use crate::ClientEvent;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GlobalEventKey {
    SessionStatus(SessionId),
    AuthUpdated(String),
    LoginProgress(String),
    TransportEvicted(String),
    NetworkStatus,
    RemoteStatus,
    UpdateStatus,
    VoicePartial(String),
}

pub(crate) fn global_event_key(event: &Event) -> Option<GlobalEventKey> {
    match event {
        Event::SessionStatus { session, .. } => {
            Some(GlobalEventKey::SessionStatus(session.clone()))
        }
        Event::AuthUpdated(info) => Some(GlobalEventKey::AuthUpdated(info.id.clone())),
        // The URL stage is the only place the sign-in link reaches a client
        // that could not open a browser; a following "Waiting" must not
        // overwrite it in the queue.
        Event::LoginProgress {
            stage: pled_harness_types::LoginStage::OpenUrl { .. },
            ..
        } => None,
        Event::LoginProgress { provider, .. } => {
            Some(GlobalEventKey::LoginProgress(provider.clone()))
        }
        Event::TransportEvicted { provider, .. } => {
            Some(GlobalEventKey::TransportEvicted(provider.clone()))
        }
        // Each status is the whole state: only the latest one matters.
        Event::NetworkStatus(_) => Some(GlobalEventKey::NetworkStatus),
        Event::RemoteStatus(_) => Some(GlobalEventKey::RemoteStatus),
        Event::UpdateStatus(_) => Some(GlobalEventKey::UpdateStatus),
        Event::VoiceTranscript {
            stream_id,
            is_final: false,
            ..
        } => Some(GlobalEventKey::VoicePartial(stream_id.clone())),
        _ => None,
    }
}

pub(super) fn can_merge_delta(previous: &ClientEvent, next: &ClientEvent) -> bool {
    match (previous, next) {
        (
            ClientEvent::Event {
                context: previous_context,
                event:
                    Event::TextDelta {
                        agent: previous_agent,
                        item_seq: previous_item,
                        ..
                    },
                ..
            },
            ClientEvent::Event {
                context: next_context,
                event:
                    Event::TextDelta {
                        agent: next_agent,
                        item_seq: next_item,
                        ..
                    },
                ..
            },
        ) => {
            previous_context == next_context
                && previous_agent == next_agent
                && previous_item == next_item
        }
        (
            ClientEvent::Event {
                context: previous_context,
                event:
                    Event::ReasoningDelta {
                        agent: previous_agent,
                        item_seq: previous_item,
                        ..
                    },
                ..
            },
            ClientEvent::Event {
                context: next_context,
                event:
                    Event::ReasoningDelta {
                        agent: next_agent,
                        item_seq: next_item,
                        ..
                    },
                ..
            },
        ) => {
            previous_context == next_context
                && previous_agent == next_agent
                && previous_item == next_item
        }
        _ => false,
    }
}

pub(super) fn merge_delta(previous: &mut ClientEvent, next: &ClientEvent) {
    match (previous, next) {
        (
            ClientEvent::Event {
                seq: previous_seq,
                event:
                    Event::TextDelta {
                        text: previous_text,
                        ..
                    },
                ..
            },
            ClientEvent::Event {
                seq: next_seq,
                event: Event::TextDelta {
                    text: next_text, ..
                },
                ..
            },
        ) => {
            previous_text.push_str(next_text);
            *previous_seq = *next_seq;
        }
        (
            ClientEvent::Event {
                seq: previous_seq,
                event:
                    Event::ReasoningDelta {
                        text: previous_text,
                        ..
                    },
                ..
            },
            ClientEvent::Event {
                seq: next_seq,
                event:
                    Event::ReasoningDelta {
                        text: next_text, ..
                    },
                ..
            },
        ) => {
            previous_text.push_str(next_text);
            *previous_seq = *next_seq;
        }
        _ => {}
    }
}
