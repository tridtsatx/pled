//! The provider wait the main agent's request is in (`Event::ProviderWait`),
//! as the activity line shows it: `retrying in 12s · attempt 2/5 (429)` or
//! `waiting for provider slot`. The countdown needs no timer of its own — the
//! line is redrawn on the animation tick that runs while a turn is live.

use pled_harness_types::ProviderWait;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingWait {
    pub wait: ProviderWait,
    /// Milliseconds until the retry goes out, as of when the event landed;
    /// the phase's own age counts it down, so drawing never reads the clock.
    pub delay_ms: u64,
}

impl PendingWait {
    /// `now_ms`: the wall clock (Unix ms) when the event arrived.
    pub fn received(wait: ProviderWait, now_ms: u64) -> Self {
        let delay_ms = match &wait {
            ProviderWait::Retrying { until_ms, .. } => until_ms.saturating_sub(now_ms),
            ProviderWait::Queued => 0,
        };
        Self { wait, delay_ms }
    }

    /// The label `elapsed_ms` into the wait.
    pub fn label(&self, elapsed_ms: u64) -> String {
        self.wait.label(self.delay_ms.saturating_sub(elapsed_ms))
    }
}
