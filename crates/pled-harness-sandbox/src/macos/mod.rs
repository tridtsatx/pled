//! macOS runner: a Seatbelt (SBPL) profile from a resolved policy ([`profile`]),
//! the `sandbox-exec` command line around it ([`wrap`]) and the once-per-process
//! availability probe ([`probe`]).
//!
//! The profile builder and the command line are pure (they only stat the paths
//! they are given), so they are compiled and unit-tested on every platform; only
//! [`probe`] and the live tests actually run `sandbox-exec`.
//!
//! Ported from OpenAI Codex's Seatbelt runner (`codex-rs/sandboxing`,
//! Apache-2.0, <https://github.com/openai/codex>): the `.sbpl` base policies in
//! `sbpl/`, the `-D` parameter scheme, the `file-write-unlink` guard on ancestors
//! of protected paths and the `/usr/bin/sandbox-exec` launch. See [`profile`].

pub(crate) mod probe;
pub(crate) mod profile;
pub(crate) mod wrap;

#[cfg(all(test, target_os = "macos"))]
mod live_tests;
#[cfg(test)]
mod profile_tests;
