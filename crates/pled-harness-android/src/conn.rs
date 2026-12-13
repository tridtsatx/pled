//! The state of the link to the computer, folded from what the client reports.

use pled_harness_client::ClientEvent;

#[cfg(test)]
#[path = "conn_tests.rs"]
mod conn_tests;

/// What the screens say when the client ends without telling why.
const CLOSED: &str = "The connection closed.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conn {
    /// Dialing the relay with the saved identity.
    Connecting,
    Connected,
    /// The link dropped; the client dials again by itself. `reason` is why it dropped.
    Reconnecting {
        attempt: u32,
        reason: String,
    },
    /// The link dropped and the client's own retries have not started yet.
    Offline {
        reason: String,
    },
    /// The link could not be made, or ended for good (the computer removed this phone, the
    /// client gave up): the user retries or pairs again.
    Failed(String),
}

impl Conn {
    /// Folds one client event: the link coming up, dropping, and re-dialling.
    pub fn on_client(&mut self, event: &ClientEvent) {
        match event {
            ClientEvent::Connected { .. } => *self = Self::Connected,
            ClientEvent::Disconnected { reason, .. } => {
                *self = Self::Offline {
                    reason: reason.clone(),
                }
            }
            ClientEvent::Reconnecting { attempt, .. } => {
                *self = Self::Reconnecting {
                    attempt: *attempt,
                    reason: self.reason().unwrap_or_default().to_owned(),
                }
            }
            // Session traffic does not move the link.
            ClientEvent::AttachFailed { .. }
            | ClientEvent::Snapshot { .. }
            | ClientEvent::ResyncNeeded { .. }
            | ClientEvent::Event { .. } => {}
        }
    }

    /// The client's event stream ended: it will not dial again. The last reason it gave is the
    /// one to show (a terminal `Disconnected` arrives just before the end).
    pub fn ended(&mut self) {
        let reason = self.reason().filter(|reason| !reason.is_empty());
        *self = Self::Failed(reason.unwrap_or(CLOSED).to_owned());
    }

    /// Why the link is not up, as far as the client said.
    fn reason(&self) -> Option<&str> {
        match self {
            Self::Reconnecting { reason, .. } | Self::Offline { reason } => Some(reason),
            Self::Failed(reason) => Some(reason),
            Self::Connecting | Self::Connected => None,
        }
    }

    /// The failure to show with its Retry, once the link is down for good.
    pub fn failure(&self) -> Option<&str> {
        match self {
            Self::Failed(error) => Some(error),
            Self::Connecting
            | Self::Connected
            | Self::Reconnecting { .. }
            | Self::Offline { .. } => None,
        }
    }

    /// Whether the client is dialing, or will: a list that is empty now may fill soon.
    pub fn is_pending(&self) -> bool {
        matches!(
            self,
            Self::Connecting | Self::Reconnecting { .. } | Self::Offline { .. }
        )
    }
}
