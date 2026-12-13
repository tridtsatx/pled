//! The saved usage resets of the providers the client has asked about
//! (`Reply::ResetCredits`, and the list inside `Reply::ResetRedeemed`): what the
//! limits panel shows and `/reset-usage` prints. A copy is asked for again only when
//! the panel is about to show it and it is stale — one request, never a timer.

use std::collections::BTreeMap;
use std::time::Instant;

use pled_harness_types::{Request, ResetCredits};

use super::rate_limit_clock::RateLimitClock;

#[cfg(test)]
#[path = "reset_credits_tests.rs"]
mod reset_credits_tests;

/// Providers held; far more than hold a ChatGPT plan. Owner: `ClientState`.
pub const MAX_RESET_CREDIT_PROVIDERS: usize = super::MAX_TRANSPORT_RATE_LIMIT_PROVIDERS;

#[derive(Clone, Debug, Default)]
pub struct ResetCreditsState {
    by_provider: BTreeMap<String, ResetCredits>,
    clock: RateLimitClock,
    /// `/reset-usage` was typed: the next list also goes into the transcript.
    pub announce: bool,
}

impl ResetCreditsState {
    /// The last list `provider` answered.
    pub fn get(&self, provider: &str) -> Option<&ResetCredits> {
        self.by_provider.get(provider)
    }

    /// A list arrived; the oldest provider makes room when the table is full.
    pub fn note(&mut self, list: ResetCredits, now: Instant) {
        self.clock.note_received(&list.provider, now);
        if !self.by_provider.contains_key(&list.provider)
            && self.by_provider.len() >= MAX_RESET_CREDIT_PROVIDERS
            && let Some(first) = self.by_provider.keys().next().cloned()
        {
            self.by_provider.remove(&first);
        }
        self.by_provider.insert(list.provider.clone(), list);
    }

    /// The request that asks for `provider`'s list, when the copy is missing or
    /// stale and no ask went out meanwhile; records the ask.
    pub fn refresh_request(&mut self, provider: &str, now: Instant) -> Option<Request> {
        self.clock
            .take_refresh(provider, now)
            .then(|| Request::ResetCredits {
                provider: provider.to_string(),
            })
    }
}
