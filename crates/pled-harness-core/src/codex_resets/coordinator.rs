//! The process-wide state automatic spending needs: which episodes were tried, the
//! last usage windows a response reported, the last credit list, and who is spending.
//! Parallel sessions share one ChatGPT account and must not race into a double spend.
//!
//! Memory is capped (at most [`MAX_PROVIDERS`] providers, each with a handful of
//! small values), nothing here ticks, and the credit list expires on its own TTL.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use pled_harness_types::{RateWindowInfo, ResetCredits};

use super::plan::{Episodes, WINDOWS_FRESH_MS, Window, chat_windows};

/// A credit list is read again after this long (the usage report's cache time).
pub const CREDITS_TTL_MS: i64 = 5 * 60_000;
/// Sweeps of one provider are at least this far apart: the episode keys make a
/// repeat harmless, this only spares the planning.
pub const SWEEP_MIN_INTERVAL_MS: i64 = 60_000;
/// Providers tracked; far more than hold ChatGPT credits.
const MAX_PROVIDERS: usize = 16;

#[cfg(test)]
#[path = "coordinator_tests.rs"]
mod coordinator_tests;

#[derive(Default)]
struct Slot {
    episodes: Episodes,
    windows: Option<(i64, Vec<Window>)>,
    credits: Option<(i64, ResetCredits)>,
    last_sweep_ms: Option<i64>,
    redeeming: bool,
    touched_ms: i64,
}

#[derive(Default)]
pub struct Coordinator {
    slots: Mutex<HashMap<String, Slot>>,
}

/// The one spend in flight for a provider; dropped, it frees the provider again.
pub struct RedeemGuard<'a> {
    coordinator: &'a Coordinator,
    provider: String,
}

impl Drop for RedeemGuard<'_> {
    fn drop(&mut self) {
        self.coordinator
            .with(&self.provider, |slot| slot.redeeming = false);
    }
}

impl Coordinator {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Runs `f` on `provider`'s slot, making it (and dropping the least recently
    /// touched provider when the table is full).
    fn with<R>(&self, provider: &str, f: impl FnOnce(&mut Slot) -> R) -> R {
        let mut slots = self.lock();
        if slots.len() >= MAX_PROVIDERS
            && !slots.contains_key(provider)
            && let Some(oldest) = slots
                .iter()
                .filter(|(_, slot)| !slot.redeeming)
                .min_by_key(|(_, slot)| slot.touched_ms)
                .map(|(key, _)| key.clone())
        {
            slots.remove(&oldest);
        }
        f(slots.entry(provider.to_string()).or_default())
    }

    /// The usage windows a response just reported.
    pub fn note_windows(&self, provider: &str, windows: &[RateWindowInfo], now_ms: i64) {
        let windows = chat_windows(windows);
        self.with(provider, |slot| {
            slot.touched_ms = now_ms;
            slot.windows = Some((now_ms, windows));
        });
    }

    /// The reported windows, when recent enough to say anything about the use now.
    pub fn fresh_windows(&self, provider: &str, now_ms: i64) -> Vec<Window> {
        self.with(provider, |slot| match &slot.windows {
            Some((at, windows)) if now_ms.saturating_sub(*at) <= WINDOWS_FRESH_MS => {
                windows.clone()
            }
            _ => Vec::new(),
        })
    }

    pub fn cached_credits(&self, provider: &str, now_ms: i64) -> Option<ResetCredits> {
        self.with(provider, |slot| match &slot.credits {
            Some((at, credits)) if now_ms.saturating_sub(*at) <= CREDITS_TTL_MS => {
                Some(credits.clone())
            }
            _ => None,
        })
    }

    pub fn store_credits(&self, provider: &str, now_ms: i64, credits: ResetCredits) {
        self.with(provider, |slot| {
            slot.touched_ms = now_ms;
            slot.credits = Some((now_ms, credits));
        });
    }

    /// A spend changed the list: the cached copy is stale.
    pub fn invalidate_credits(&self, provider: &str) {
        self.with(provider, |slot| slot.credits = None);
    }

    /// Whether a sweep of `provider` may run now; records it when it may.
    pub fn claim_sweep(&self, provider: &str, now_ms: i64) -> bool {
        self.with(provider, |slot| {
            if slot
                .last_sweep_ms
                .is_some_and(|at| now_ms.saturating_sub(at) < SWEEP_MIN_INTERVAL_MS)
            {
                return false;
            }
            slot.touched_ms = now_ms;
            slot.last_sweep_ms = Some(now_ms);
            true
        })
    }

    /// Claims the spend of `provider`; `None` while another one is in flight.
    pub fn begin_redeem(&self, provider: &str) -> Option<RedeemGuard<'_>> {
        let free = self.with(provider, |slot| {
            !std::mem::replace(&mut slot.redeeming, true)
        });
        free.then(|| RedeemGuard {
            coordinator: self,
            provider: provider.to_string(),
        })
    }

    pub fn episodes(&self, provider: &str) -> Episodes {
        self.with(provider, |slot| slot.episodes.clone())
    }

    pub fn record_attempt(&self, provider: &str, key: &str, now_ms: i64) {
        self.with(provider, |slot| slot.episodes.record_attempt(key, now_ms));
    }

    pub fn defer(&self, provider: &str, key: &str, now_ms: i64) {
        self.with(provider, |slot| slot.episodes.defer(key, now_ms));
    }
}

/// The coordinator of this process.
pub fn global() -> &'static Coordinator {
    static GLOBAL: OnceLock<Coordinator> = OnceLock::new();
    GLOBAL.get_or_init(Coordinator::default)
}
