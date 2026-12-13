//! How long a request may stay silent before it fails with a clear error.
//!
//! `provider.stream_idle_secs` (× the effort factor) bounds the silence
//! between bytes of a streaming body. Waiting for the *start* of a response
//! needs tighter bounds: a blackholed route (a region block that drops
//! packets, a dead proxy) otherwise looks like "Thinking…" for minutes.
//!
//! - **Response headers**: at most [`RESPONSE_HEADERS_TIMEOUT`]. Servers send
//!   the status line as soon as they accept a request, however long the model
//!   thinks afterwards.
//! - **First byte** of the body: at most [`FIRST_BYTE_TIMEOUT`] × the effort
//!   factor (a reasoning model may think a while before the first token),
//!   never more than the idle budget.
//!
//! `stream_idle_secs = 0` disables every bound, as it always did.

use pled_harness_types::Effort;

/// Longest wait for the status line and headers of a response.
pub(crate) const RESPONSE_HEADERS_TIMEOUT_SECS: u64 = 30;
/// Longest wait for the first body byte at low effort (× the effort factor).
pub(crate) const FIRST_BYTE_TIMEOUT_SECS: u64 = 60;

/// The silence budgets of one streaming request, in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamWaits {
    /// Between bytes once the body streams.
    pub idle_secs: u64,
    /// Until the status line and headers arrive.
    pub headers_secs: u64,
    /// Until the first body byte arrives.
    pub first_byte_secs: u64,
}

impl StreamWaits {
    /// `None` when the idle timeout is disabled (`stream_idle_secs == 0`).
    pub(crate) fn new(stream_idle_secs: u64, effort: Effort) -> Option<Self> {
        if stream_idle_secs == 0 {
            return None;
        }
        let factor = effort.idle_timeout_factor();
        let idle_secs = stream_idle_secs.saturating_mul(factor).max(1);
        Some(Self {
            idle_secs,
            headers_secs: idle_secs.min(RESPONSE_HEADERS_TIMEOUT_SECS),
            first_byte_secs: idle_secs.min(FIRST_BYTE_TIMEOUT_SECS.saturating_mul(factor)),
        })
    }

    /// The same budget for the idle wait only (bounded by the idle seconds
    /// given, as the pre-split callers passed them).
    pub(crate) fn from_idle(idle_secs: u64) -> Self {
        let idle_secs = idle_secs.max(1);
        Self {
            idle_secs,
            headers_secs: idle_secs.min(RESPONSE_HEADERS_TIMEOUT_SECS),
            first_byte_secs: idle_secs,
        }
    }
}

#[cfg(test)]
#[path = "timeouts_tests.rs"]
mod timeouts_tests;
