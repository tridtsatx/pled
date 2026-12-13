//! How this crate talks to the relay: the room URL and the framing. The frames themselves
//! are `pled-harness-relay-wire`, the codec the relay is built on (docs/remote-relay.md).
//!
//! One WebSocket per party, `Binary` messages only:
//! - URL: `<relay>?room=<32 lowercase hex>&role=host|device`.
//! - A device sends and receives bare payloads (it only ever talks to the host).
//! - The host's socket multiplexes every device: the relay announces the room's limits with
//!   `HELLO`, a device's arrival and departure with `JOINED` / `LEFT`, and tags a device's
//!   payload with its slot (`DATA`); the host answers with `DATA` for a slot or `KICK` to
//!   drop a device.
//!
//! The payloads are opaque to the relay: Noise handshake and transport messages.

use crate::keys::{PublicKey, room_id_hex};

pub use pled_harness_relay_wire::{
    DATA_HEADER, HostFrame, RelayFrame, VERSION, WireError, close, parse_relay_frame,
};

/// Largest payload one relay frame carries: a Noise message plus the mode/prefix byte.
pub const MAX_PAYLOAD: usize = 65535 + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Device,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Device => "device",
        }
    }
}

/// The URL a party of `role` dials to join the room of `host`.
pub fn endpoint(relay_url: &str, host: &PublicKey, role: Role) -> String {
    format!(
        "{}?room={}&role={}",
        relay_url.trim_end_matches('?'),
        room_id_hex(host),
        role.as_str()
    )
}

#[cfg(test)]
#[path = "relay_wire_tests.rs"]
mod relay_wire_tests;
