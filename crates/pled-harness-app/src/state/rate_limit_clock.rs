//! When the client last got and last asked for each provider's subscription
//! usage windows, so showing them (the Activity rail's Context card, the
//! context popover) asks the daemon for a fresh copy only when the one it has
//! is stale — one `Request::RefreshRateLimits`, never a timer.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "rate_limit_clock_tests.rs"]
mod rate_limit_clock_tests;

/// Windows older than this are refreshed when shown.
pub const RATE_LIMIT_STALE_AFTER: Duration = Duration::from_secs(5 * 60);

/// Bounded by [`super::MAX_TRANSPORT_RATE_LIMIT_PROVIDERS`] per map; owned by
/// `ClientState`.
#[derive(Clone, Debug, Default)]
pub struct RateLimitClock {
    received: BTreeMap<String, Instant>,
    requested: BTreeMap<String, Instant>,
}

impl RateLimitClock {
    pub fn note_received(&mut self, provider: &str, now: Instant) {
        stamp(&mut self.received, provider, now);
    }

    /// Whether `provider`'s windows should be asked for at `now`: the copy is
    /// missing or stale, and no ask went out within the same span (a provider
    /// without a usage endpoint never answers, and must not be asked per frame).
    pub fn should_refresh(&self, provider: &str, now: Instant) -> bool {
        let fresh = |map: &BTreeMap<String, Instant>| {
            map.get(provider)
                .is_some_and(|at| now.saturating_duration_since(*at) < RATE_LIMIT_STALE_AFTER)
        };
        !fresh(&self.received) && !fresh(&self.requested)
    }

    /// [`Self::should_refresh`], recording the ask when it says yes.
    pub fn take_refresh(&mut self, provider: &str, now: Instant) -> bool {
        let due = self.should_refresh(provider, now);
        if due {
            stamp(&mut self.requested, provider, now);
        }
        due
    }
}

fn stamp(map: &mut BTreeMap<String, Instant>, provider: &str, now: Instant) {
    if map.len() >= super::MAX_TRANSPORT_RATE_LIMIT_PROVIDERS
        && !map.contains_key(provider)
        && let Some(oldest) = map
            .iter()
            .min_by_key(|(_, at)| **at)
            .map(|(key, _)| key.clone())
    {
        map.remove(&oldest);
    }
    map.insert(provider.to_string(), now);
}
