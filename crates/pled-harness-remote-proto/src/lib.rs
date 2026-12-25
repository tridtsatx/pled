//! Sans-IO remote-control protocol core shared by native hosts, native devices, and WASM web
//! clients. Contains no async runtime, no sockets, no TLS, and no filesystem access.
//!
//! Compile-time assertions in `pled-harness-remote` verify that the mirrored protocol constants
//! stay identical to `pled-harness-types` and `pled-harness-relay-wire`.

pub mod chunk;
pub mod error;
pub mod keys;
pub mod noise;
pub mod pairing;
pub mod url;

pub use error::ProtoError;
pub use pairing::PairingCode;
pub use url::{validate_local_listen, validate_relay_url, validate_remote_url};

/// Daemon wire protocol version spoken over established remote-control sessions.
pub const PROTOCOL_VERSION: u32 = 36;
/// Longest device name kept (characters).
pub const REMOTE_DEVICE_NAME_MAX_CHARS: usize = 48;
/// Most devices one Pled Harness installation pairs with.
pub const REMOTE_MAX_DEVICES: usize = 16;
/// Longest relay or remote URL accepted.
pub const REMOTE_RELAY_URL_MAX_CHARS: usize = 256;
/// Seconds a pairing offer stays valid.
pub const REMOTE_PAIRING_TTL_SECS: i64 = 600;
/// Largest payload one relay frame carries: a Noise message plus the mode/prefix byte.
pub const MAX_PAYLOAD: usize = 65535 + 1;
