//! Subscription usage windows fetched from a provider's usage endpoint
//! (`Provider::fetch_rate_limits`, OpenCode Go today) and sent to clients as
//! `Event::TransportRateLimit`.
//!
//! Two triggers, no timers: a finished request of the provider (at most once
//! per [`AFTER_REQUEST_INTERVAL`]) and a client's `Request::RefreshRateLimits`
//! when it shows the windows and its copy is stale (at most once per
//! [`ON_DEMAND_INTERVAL`]). Windows that ride on reply headers (ChatGPT/Codex)
//! come through the request's `WaitObserver` instead.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pled_harness_provider::Provider;
use pled_harness_types::{Event, RateWindowInfo};

#[cfg(test)]
#[path = "limits_tests.rs"]
mod limits_tests;

/// A request finished: refetch when the last fetch is older than this.
pub const AFTER_REQUEST_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// A client asked: the daemon still refuses repeats closer than this.
pub const ON_DEMAND_INTERVAL: Duration = Duration::from_secs(60);
/// Providers whose last fetch time is remembered; far more than are configured.
const MAX_TRACKED: usize = 64;

/// When each provider's usage was last fetched (attempted), process-wide like
/// the providers themselves. Bounded by [`MAX_TRACKED`].
fn last_fetch() -> &'static Mutex<HashMap<String, Instant>> {
    static LAST: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    LAST.get_or_init(Mutex::default)
}

/// Whether a fetch for `provider` may go out now; records it when it may.
fn claim(map: &mut HashMap<String, Instant>, provider: &str, now: Instant, min: Duration) -> bool {
    if let Some(at) = map.get(provider)
        && now.saturating_duration_since(*at) < min
    {
        return false;
    }
    if map.len() >= MAX_TRACKED && !map.contains_key(provider) {
        // Forget the oldest entry: it is the one least likely to be throttled.
        if let Some(oldest) = map
            .iter()
            .min_by_key(|(_, at)| **at)
            .map(|(key, _)| key.clone())
        {
            map.remove(&oldest);
        }
    }
    map.insert(provider.to_string(), now);
    true
}

/// Fetches `provider`'s windows in the background when the throttle allows
/// and hands them to `emit`. Nothing is emitted when the provider has no usage
/// endpoint or the fetch fails (logged without the key).
pub(crate) fn spawn_refresh(
    provider_id: &str,
    provider: Arc<dyn Provider>,
    min_interval: Duration,
    emit: impl FnOnce(Event) + Send + 'static,
) {
    let allowed = {
        let mut map = last_fetch().lock().unwrap_or_else(|p| p.into_inner());
        claim(&mut map, provider_id, Instant::now(), min_interval)
    };
    if !allowed {
        return;
    }
    let provider_id = provider_id.to_string();
    tokio::spawn(async move {
        match provider.fetch_rate_limits().await {
            Ok(Some(windows)) if !windows.is_empty() => {
                emit(rate_limit_event(provider_id, windows))
            }
            Ok(_) => {}
            Err(err) => log::warn!("usage limits of {provider_id}: {err}"),
        }
    });
}

pub(crate) fn rate_limit_event(provider: String, windows: Vec<RateWindowInfo>) -> Event {
    Event::TransportRateLimit { provider, windows }
}

impl crate::core::Core {
    /// `Request::RefreshRateLimits`: fetch `provider`'s windows in the
    /// background and push them to every attached client.
    pub(crate) fn refresh_rate_limits(&self, provider: &str) {
        let Some(handle) = self.providers().get(provider) else {
            return;
        };
        let core = self.self_weak.get().cloned().unwrap_or_default();
        spawn_refresh(provider, handle, ON_DEMAND_INTERVAL, move |event| {
            if let Some(core) = core.upgrade() {
                core.broadcast_event(event);
            }
        });
    }
}
