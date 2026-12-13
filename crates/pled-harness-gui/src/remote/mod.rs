//! A window that drives a Pled Harness daemon on another machine through the relay
//! (`pled --remote [name]`, or "Connect to a remote Pled Harness…" in the palette).
//!
//! The paired-host bookkeeping (directories, names, pairing, connecting) is
//! `pled_harness_remote_client::hosts`, shared with the terminal UI; this module keeps the
//! window's own gating and re-exports it for the GUI's callers.
//!
//! No local daemon is started for a remote window, and nothing checks the host's version: the
//! link carries the protocol handshake. When the link drops the client dials the relay again
//! with the saved identity by itself.

#[cfg(feature = "standalone")]
pub(crate) mod dialog;
pub mod gate;
#[cfg(feature = "standalone")]
pub(crate) mod open_url;

pub use pled_harness_remote_client::hosts::{
    DEFAULT_NAME, HostError as RemoteError, MAX_NAME_CHARS, REMOTES_DIR, RemoteHost, choose,
    default_device_name, is_valid_name, paired_names, remotes_dir,
};
