//! Model output speed (tokens per second): the arithmetic shared by the daemon
//! (per request, persisted per model) and the clients (turn and session figures,
//! the live estimate while a reply streams).
//!
//! Definition: output tokens ÷ streaming time, where streaming time runs from
//! the request's first output token (text, reasoning or tool-call arguments)
//! to the end of its stream. The wait for the first token is latency, not
//! speed, and is left out.

#[cfg(test)]
#[path = "throughput_tests.rs"]
mod throughput_tests;

/// Below this the stream is too short to time: a single burst of a few tokens
/// would report thousands of tokens per second.
pub const MIN_STREAM_MS: u64 = 100;

/// Below this many output tokens a request says nothing about speed (a bare
/// tool call, a one-word answer).
pub const MIN_OUTPUT_TOKENS: u64 = 8;

/// Samples a persisted per-model mean averages over before it turns into an
/// exponential moving average with weight `1 / MEAN_SAMPLE_CAP`: recent
/// requests count, a model that got faster is not held back by its history.
pub const MEAN_SAMPLE_CAP: u32 = 32;

/// Upper plausibility bound on a single measured stream (tokens per second).
/// Buffered bursts exceeding this are ignored rather than poisoning EWMA or UI.
pub const MAX_PLAUSIBLE_TPS: f64 = 1500.0;

/// Tokens per second of one stream; `None` when it is too short to time or implausibly bursty.
pub fn tokens_per_sec(output_tokens: u64, stream_ms: u64) -> Option<f32> {
    if output_tokens < MIN_OUTPUT_TOKENS || stream_ms < MIN_STREAM_MS {
        return None;
    }
    let tps = output_tokens as f64 * 1000.0 / stream_ms as f64;
    (tps.is_finite() && tps <= MAX_PLAUSIBLE_TPS).then_some(tps as f32)
}

/// Output tokens and streaming time summed over several requests (a turn, a
/// session). The rate is time-weighted: total tokens over total time, so a long
/// request weighs more than a short one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThroughputTally {
    pub output_tokens: u64,
    pub stream_ms: u64,
}

impl ThroughputTally {
    /// Counts one request; requests too short to time are left out entirely,
    /// so they do not dilute the rate with time that carried no tokens.
    pub fn add(&mut self, output_tokens: u64, stream_ms: u64) {
        if tokens_per_sec(output_tokens, stream_ms).is_some() {
            self.output_tokens = self.output_tokens.saturating_add(output_tokens);
            self.stream_ms = self.stream_ms.saturating_add(stream_ms);
        }
    }

    pub fn tps(&self) -> Option<f32> {
        tokens_per_sec(self.output_tokens, self.stream_ms)
    }
}

/// Folds `sample` into a persisted mean of `count` samples: a plain running
/// mean up to [`MEAN_SAMPLE_CAP`] samples, an EWMA with weight
/// `1 / MEAN_SAMPLE_CAP` after that. Returns the new `(mean, count)`; `count`
/// never exceeds the cap. A non-finite or non-positive sample changes nothing.
pub fn blend_mean(prev: Option<(f64, u32)>, sample: f64) -> Option<(f64, u32)> {
    let valid = sample.is_finite() && sample > 0.0;
    match prev {
        Some((mean, count)) if mean.is_finite() && mean > 0.0 && count > 0 => {
            if !valid {
                return Some((mean, count.min(MEAN_SAMPLE_CAP)));
            }
            let next = count.saturating_add(1).min(MEAN_SAMPLE_CAP);
            Some((mean + (sample - mean) / f64::from(next), next))
        }
        // A corrupt or empty previous value starts over.
        Some(_) | None => valid.then_some((sample, 1)),
    }
}

/// Live estimate while a reply streams: `chars` of streamed text (≈4 per
/// token) over the time since its first delta. Replaced by the real figure
/// once the request's usage arrives.
pub fn estimated_tps(chars: u64, elapsed_ms: u64) -> Option<f32> {
    tokens_per_sec(chars.div_ceil(4), elapsed_ms)
}

/// `"85 tok/s"`, `"8.5 tok/s"` under ten.
pub fn format_tps(tps: f32) -> String {
    if tps < 9.95 {
        format!("{tps:.1} tok/s")
    } else {
        format!("{:.0} tok/s", tps.round())
    }
}
