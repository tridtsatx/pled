//! Remote control: a paired device reaches the daemon through a relay that only ever
//! sees ciphertext.
//!
//! - [`host`]: the daemon's side. One outbound WebSocket to the relay while
//!   `remote.enabled`, Noise sessions per device slot ([`slot`]), pairing offers
//!   ([`pairing`]), the device list ([`devices`]), the host key ([`identity`]). Each
//!   established session is handed to an [`slot::Acceptor`] as a plaintext duplex stream;
//!   the daemon serves it like a local client connection.
//! - [`device`]: the other side — pair from a code, reconnect, get a plaintext stream.
//!   `pled remote connect` and the Android client follow it.
//! - [`noise`]: the handshakes (`XXpsk3` to pair, `KK` after), the transport, rekeying.
//! - [`relay_wire`]: the room URL and the relay's host-link frames (`pled-harness-relay-wire`).
//!
//! Security model: the relay is untrusted. A pairing code carries the host's key, so the
//! device pins it; the one-time secret (a Noise PSK) proves the device holds the code;
//! afterwards each side's static key is checked on every session (`KK`).

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod chunk;
pub mod device;
pub mod devices;
pub mod error;
mod files;
pub mod host;
pub mod identity;
pub mod keys;
mod link;
pub mod noise;
pub mod pairing;
pub mod pump;
pub mod relay_client;
pub mod relay_wire;
mod shared;
pub mod slot;

pub use device::{DeviceIdentity, DeviceLink, LinkHandle};
pub use error::RemoteError;
pub use host::{HostHandle, HostOptions, RemoteHost};
pub use pairing::PairingCode;
pub use slot::{Acceptor, PeerInfo};
