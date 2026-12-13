//! Wire format v1 of the host link, shared by the relay (`pled-relay`) and its client in the
//! daemon (`pled-harness-remote`): one codec for both directions, so the two cannot drift. No IO
//! and no async runtime here. Only the host speaks it; a device sends and receives its
//! payload bare (the relay adds and strips the slot on the host side). All frames are WebSocket
//! binary messages; a text message from either side is a protocol error.
//!
//! ```text
//! relay -> host   0x01 HELLO   [version u8][max_devices u8]       sent once, right after the upgrade
//!                 0x02 JOINED  [slot u8]                          a device took a slot
//!                 0x03 LEFT    [slot u8]                          a device's slot is free again
//!                 0x10 DATA    [slot u8][payload ..]              a device's frame, tagged
//! host -> relay   0x10 DATA    [slot u8][payload ..]              forwarded bare to that device
//!                 0x20 KICK    [slot u8]                          close that device (revocation)
//! ```

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use bytes::{BufMut, Bytes, BytesMut};

/// WebSocket close codes the relay sends.
pub mod close {
    pub const GOING_AWAY: u16 = 1001;
    pub const PROTOCOL: u16 = 1002;
    pub const UNSUPPORTED: u16 = 1003;
    pub const POLICY: u16 = 1008;
    pub const TOO_BIG: u16 = 1009;
    /// To a device: the room's host went offline.
    pub const HOST_GONE: u16 = 4001;
    /// To a host or its devices: another host took the room.
    pub const REPLACED: u16 = 4002;
    /// To a device: the host removed it (revocation).
    pub const KICKED: u16 = 4003;
}

/// Version announced in `HELLO`.
pub const VERSION: u8 = 1;

const HELLO: u8 = 0x01;
const JOINED: u8 = 0x02;
const LEFT: u8 = 0x03;
const DATA: u8 = 0x10;
const KICK: u8 = 0x20;

/// Header bytes the host link adds in front of a device payload.
pub const DATA_HEADER: usize = 2;

pub fn hello(max_devices: u8) -> Bytes {
    Bytes::from(vec![HELLO, VERSION, max_devices])
}

pub fn joined(slot: u8) -> Bytes {
    Bytes::from(vec![JOINED, slot])
}

pub fn left(slot: u8) -> Bytes {
    Bytes::from(vec![LEFT, slot])
}

/// A device payload tagged with its slot, for the host.
pub fn data(slot: u8, payload: &[u8]) -> Bytes {
    let mut out = BytesMut::with_capacity(DATA_HEADER + payload.len());
    out.put_u8(DATA);
    out.put_u8(slot);
    out.put_slice(payload);
    out.freeze()
}

/// What the host asks of the relay.
#[derive(Debug, PartialEq, Eq)]
pub enum HostFrame {
    /// Forward `payload` to the device in `slot`.
    Data { slot: u8, payload: Bytes },
    /// Disconnect the device in `slot`.
    Kick { slot: u8 },
}

impl HostFrame {
    /// The frame as the relay reads it.
    pub fn encode(&self) -> Bytes {
        match self {
            Self::Data { slot, payload } => {
                let mut out = BytesMut::with_capacity(DATA_HEADER + payload.len());
                out.put_u8(DATA);
                out.put_u8(*slot);
                out.put_slice(payload);
                out.freeze()
            }
            Self::Kick { slot } => Bytes::from(vec![KICK, *slot]),
        }
    }
}

/// What the relay tells the host.
#[derive(Debug, PartialEq, Eq)]
pub enum RelayFrame {
    /// Sent once, right after the upgrade.
    Hello { version: u8, max_devices: u8 },
    /// A device took `slot`.
    Joined { slot: u8 },
    /// `slot` is free again.
    Left { slot: u8 },
    /// A device's payload.
    Data { slot: u8, payload: Bytes },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    #[error("empty frame")]
    Empty,
    #[error("unknown frame kind {0:#04x}")]
    UnknownKind(u8),
    #[error("truncated frame")]
    Truncated,
    #[error("trailing bytes after a control frame")]
    Trailing,
}

/// Parses a relay-to-host frame (the host's side of the link).
pub fn parse_relay_frame(frame: &Bytes) -> Result<RelayFrame, WireError> {
    let kind = *frame.first().ok_or(WireError::Empty)?;
    match kind {
        HELLO if frame.len() == 3 => Ok(RelayFrame::Hello {
            version: frame[1],
            max_devices: frame[2],
        }),
        JOINED if frame.len() == 2 => Ok(RelayFrame::Joined { slot: frame[1] }),
        LEFT if frame.len() == 2 => Ok(RelayFrame::Left { slot: frame[1] }),
        DATA if frame.len() >= DATA_HEADER => Ok(RelayFrame::Data {
            slot: frame[1],
            payload: frame.slice(DATA_HEADER..),
        }),
        HELLO if frame.len() > 3 => Err(WireError::Trailing),
        JOINED | LEFT if frame.len() > 2 => Err(WireError::Trailing),
        HELLO | JOINED | LEFT | DATA => Err(WireError::Truncated),
        other => Err(WireError::UnknownKind(other)),
    }
}

pub fn parse_host_frame(frame: &Bytes) -> Result<HostFrame, WireError> {
    let kind = *frame.first().ok_or(WireError::Empty)?;
    match kind {
        DATA if frame.len() >= DATA_HEADER => Ok(HostFrame::Data {
            slot: frame[1],
            payload: frame.slice(DATA_HEADER..),
        }),
        KICK if frame.len() == 2 => Ok(HostFrame::Kick { slot: frame[1] }),
        KICK if frame.len() > 2 => Err(WireError::Trailing),
        DATA | KICK => Err(WireError::Truncated),
        other => Err(WireError::UnknownKind(other)),
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod wire_tests;
