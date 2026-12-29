//! `pled-relay`: pairs WebSocket connections into rooms and forwards opaque binary frames
//! between one host (a Pled Harness daemon) and up to N devices (phones). It never sees keys or
//! plaintext: the payload is Noise ciphertext, end to end between host and device. Rooms live in
//! memory only; nothing is stored, and logs carry neither payloads, nor full room ids, nor
//! addresses. Protocol and limits: `docs/remote-relay.md`.
//!
//! - `GET /v1/relay?room=<32 lowercase hex>&role=host|device` upgrades to a WebSocket.
//!   A host creates (or replaces) the room; a device joins an existing room, else 404.
//! - `GET /healthz` answers `ok`; `GET /` is the landing page.
//! - With a downloads directory: `GET|HEAD /download/{name}` and a JSON listing at `/download/`.
//!   Both editions share the URLs; the `User-Agent` picks the product (`Pled-IDE/...` is the IDE,
//!   anything else the harness) and with it the directory (root, or `ide/`).
//!
//! - With a telemetry directory: opt-in anonymous usage reports (`POST|GET|DELETE
//!   /v1/telemetry/{id}`, the page `GET /telemetry/{id}`); see `telemetry`.
//!
//! - With the same directory: `POST|GET /v1/alive`, a count of installs active in the last 24
//!   hours from daily random tokens (no address stored); see `alive`.
//!
//! The host link frames are in [`wire`]; a device sends and receives its payload bare.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

mod alive;
pub mod config;
mod conn;
mod download;
mod github;
mod hub;
mod landing;
mod latest;
mod limit;
mod post_limit;
mod product;
pub mod proxy;
mod reports;
mod server;
mod site;
mod telemetry;
#[cfg(feature = "testing")]
pub mod testing;
pub use pled_harness_relay_wire as wire;

pub use server::{ROOM_ID_LEN, serve, valid_room};
pub use wire::close;
