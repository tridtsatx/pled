//! The main agent's output speed as the client shows it: a live estimate while
//! a reply streams, the turn's figure for the turn-end footer, and the session
//! average otherwise (`pled_harness_types::throughput` holds the arithmetic).
//!
//! Real figures come from `Event::RequestThroughput` (the provider's output
//! token count over the streaming time, measured in the daemon); the live
//! estimate counts streamed text until that arrives. No timer: the value is
//! read when a frame is drawn, and frames only come while something changes.

use std::time::Instant;

use pled_harness_types::SessionId;
use pled_harness_types::throughput::{ThroughputTally, estimated_tps};

#[cfg(test)]
#[path = "throughput_tests.rs"]
mod throughput_tests;

#[derive(Clone, Debug, Default)]
pub struct ThroughputMeter {
    /// The session the figures belong to; another one starts from zero.
    session: Option<SessionId>,
    /// First text delta of the request now streaming, and the chars since.
    live_since: Option<Instant>,
    live_chars: u64,
    turn: ThroughputTally,
    total: ThroughputTally,
}

impl ThroughputMeter {
    /// Ties the meter to `session`, dropping figures of any other one.
    pub fn bind(&mut self, session: Option<&SessionId>) {
        if self.session.as_ref() != session {
            *self = Self {
                session: session.cloned(),
                ..Self::default()
            };
        }
    }

    pub fn turn_started(&mut self) {
        self.turn = ThroughputTally::default();
        self.live_since = None;
        self.live_chars = 0;
    }

    /// Streamed text of the main agent (answer or reasoning).
    pub fn note_delta(&mut self, chars: usize, now: Instant) {
        self.live_since.get_or_insert(now);
        self.live_chars = self.live_chars.saturating_add(chars as u64);
    }

    /// A request finished with its real figures; the live estimate ends.
    pub fn request_finished(&mut self, output_tokens: u64, stream_ms: u64) {
        self.turn.add(output_tokens, stream_ms);
        self.total.add(output_tokens, stream_ms);
        self.live_since = None;
        self.live_chars = 0;
    }

    /// The main agent started a tool call: its text output for this request is
    /// over. A loop transport reports its figures only at the end of the turn, so
    /// without this the estimate would run on through tool runs and waits.
    pub fn output_paused(&mut self) {
        self.live_since = None;
        self.live_chars = 0;
    }

    pub fn live_tps(&self, now: Instant) -> Option<f32> {
        let since = self.live_since?;
        let elapsed = now.saturating_duration_since(since).as_millis() as u64;
        estimated_tps(self.live_chars, elapsed)
    }

    pub fn turn_tps(&self) -> Option<f32> {
        self.turn.tps()
    }

    pub fn session_tps(&self) -> Option<f32> {
        self.total.tps()
    }

    /// What the topbar shows for `session`: live while a reply streams, the
    /// session average otherwise (also between the requests of a turn).
    pub fn display_tps(
        &self,
        session: Option<&SessionId>,
        turn_active: bool,
        now: Instant,
    ) -> Option<f32> {
        if self.session.as_ref() != session {
            return None;
        }
        let live = turn_active.then(|| self.live_tps(now)).flatten();
        live.or_else(|| self.session_tps())
    }
}
