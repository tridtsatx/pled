//! Per-connection rate limiting.

use std::time::Instant;

/// Classic token bucket: `rate` tokens per second up to `burst`. Refilled lazily on each take, so
/// it costs nothing while the connection is idle.
#[derive(Debug)]
pub struct TokenBucket {
    rate: f64,
    burst: f64,
    tokens: f64,
    last: Instant,
}

impl TokenBucket {
    pub fn new(rate: u64, burst: u64, now: Instant) -> Self {
        let burst = burst.max(1) as f64;
        Self {
            rate: rate as f64,
            burst,
            tokens: burst,
            last: now,
        }
    }

    /// Takes `n` tokens; false (and nothing taken) when the bucket cannot cover them.
    pub fn take(&mut self, n: u64, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.rate).min(self.burst);
        let need = n as f64;
        if need > self.tokens {
            return false;
        }
        self.tokens -= need;
        true
    }
}

/// The two budgets of one connection: messages and bytes.
#[derive(Debug)]
pub struct ConnLimiter {
    frames: TokenBucket,
    bytes: TokenBucket,
}

impl ConnLimiter {
    pub fn new(cfg: &crate::config::Config, now: Instant) -> Self {
        Self {
            frames: TokenBucket::new(cfg.rate_frames_per_sec, cfg.burst_frames, now),
            bytes: TokenBucket::new(cfg.rate_bytes_per_sec, cfg.burst_bytes, now),
        }
    }

    /// Whether one more frame of `len` bytes is within both budgets.
    pub fn allow(&mut self, len: usize, now: Instant) -> bool {
        // A frame larger than the byte burst could never pass; the frame cap is below the burst
        // by default, and `take` refusing it just closes the connection.
        self.frames.take(1, now) && self.bytes.take(len as u64, now)
    }
}

#[cfg(test)]
#[path = "limit_tests.rs"]
mod limit_tests;
