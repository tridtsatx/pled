//! Paced reveal of streamed previews. A proportional controller reveals
//! `BASE_REVEAL_CPS + backlog * REVEAL_BACKLOG_GAIN` chars/sec, capped at
//! `MAX_REVEAL_CPS`, with the elapsed step clamped to `MAX_REVEAL_STEP`
//! so idle gaps cannot bank budget.

use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "stream_tests.rs"]
mod stream_tests;

pub const BASE_REVEAL_CPS: f32 = 180.0;
pub const REVEAL_BACKLOG_GAIN: f32 = 3.0;
pub const MAX_REVEAL_CPS: f32 = 960.0;
pub const MAX_REVEAL_STEP: Duration = Duration::from_millis(50);

/// How many chars of a `backlog` to show now. A view holding the whole text
/// drives its preview cursor with this budget.
#[derive(Clone, Copy, Debug)]
pub struct RevealPacer {
    last_reveal: Instant,
    carry: f32,
    ceiling_carry: f32,
}

impl RevealPacer {
    pub fn new(now: Instant) -> Self {
        Self {
            last_reveal: now,
            carry: 0.0,
            ceiling_carry: 0.0,
        }
    }

    /// Chars to reveal at `now` out of `backlog_chars` not yet shown. Never more than
    /// the backlog; an empty backlog resets the pacer so idle gaps bank no budget.
    pub fn budget(&mut self, now: Instant, backlog_chars: usize) -> usize {
        if backlog_chars == 0 {
            self.reset(now);
            return 0;
        }
        let dt = now
            .saturating_duration_since(self.last_reveal)
            .min(MAX_REVEAL_STEP)
            .as_secs_f32();
        self.last_reveal = now;

        let cps = BASE_REVEAL_CPS + backlog_chars as f32 * REVEAL_BACKLOG_GAIN;
        self.carry += dt * cps;
        self.ceiling_carry += dt * MAX_REVEAL_CPS;

        let controller_budget = self.carry.floor() as usize;
        let ceiling_budget = self.ceiling_carry.floor() as usize;
        let reveal = controller_budget.min(ceiling_budget).min(backlog_chars);
        self.carry -= reveal as f32;
        self.ceiling_carry -= reveal as f32;
        reveal
    }

    /// Forget banked budget (the backlog drained or was flushed).
    pub fn reset(&mut self, now: Instant) {
        self.carry = 0.0;
        self.ceiling_carry = 0.0;
        self.last_reveal = now;
    }
}
