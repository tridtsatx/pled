//! Linux runner: bubblewrap argv from a resolved policy ([`argv`]) and the
//! once-per-process availability probe ([`probe`]).
//!
//! The argv builder is pure (it only stats the paths it is given), so it is
//! compiled and unit-tested on every platform; only [`probe`] actually runs `bwrap`.

pub(crate) mod argv;
pub(crate) mod probe;

#[cfg(test)]
mod argv_tests;
#[cfg(all(test, target_os = "linux"))]
mod live_tests;
