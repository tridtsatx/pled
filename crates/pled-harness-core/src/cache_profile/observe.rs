//! Online correction of a route's cache profile: after every model response the turn loop
//! compares what the previous request left in the provider's cache with what this one read
//! back, and folds the result into the route's aggregate
//! (`pled_harness_provider::cache_board`).
//!
//! Cost: one short mutex and a few integer operations per response; the store is written
//! every few changes by the board's rule, never per token.
//!
//! Not observed: loop-transport turns (the CLI owns the requests) and the first response of
//! an agent. A compaction rewrote the history, so the response after it is not an append; the
//! gap still counts from it. A deletion that keeps a prefix reports itself through
//! [`Tracker::note_cut`] and is then folded as a cut, unless a compaction rewrote the
//! history after it.

use std::sync::Mutex;

use pled_harness_types::cache_evidence::{CacheObservation, ttl_hit};
use pled_harness_types::{ModelRoute, Usage};
use tokio::time::Instant;

use crate::agent::Agent;
use crate::session::Session;

#[cfg(test)]
#[path = "observe_tests.rs"]
mod observe_tests;

/// The last response of one agent: what its cache holds and since when.
struct Last {
    route: ModelRoute,
    /// The last real request's usage, not the ping's longer prompt.
    usage: Usage,
    /// The prefix was last used here (end of the response, or a keep-warm ping).
    touched_at: Instant,
    /// `Agent::compaction_generation` then.
    generation: u64,
}

#[derive(Default)]
struct State {
    last: Option<Last>,
    /// A cut applied since the last response: the tokens kept before its first changed token.
    cut_kept: Option<u64>,
}

/// Per-agent slot, replaced on every response and dropped with the agent.
#[derive(Default)]
pub(crate) struct Tracker {
    state: Mutex<State>,
}

impl Tracker {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// History was cut before the next request, keeping `kept_tokens` before the first
    /// changed token. Called by whoever applies a deletion. Several cuts between two
    /// requests leave only what the earliest of them kept.
    pub(crate) fn note_cut(&self, kept_tokens: u64) {
        let mut state = self.lock();
        state.cut_kept = Some(
            state
                .cut_kept
                .map_or(kept_tokens, |kept| kept.min(kept_tokens)),
        );
    }

    /// Physical prefix before applying hit odds, never the growth since the last send.
    pub(crate) fn available_prefix(&self, route: &ModelRoute, generation: u64) -> u64 {
        let state = self.lock();
        state
            .last
            .as_ref()
            .filter(|last| last.route == *route && last.generation == generation)
            .map_or(0, |last| {
                last.usage
                    .input_tokens
                    .min(state.cut_kept.unwrap_or(u64::MAX))
            })
    }

    /// One clock for the next turn, idle deadlines and the gap in the next observation.
    pub(crate) fn gap_secs(&self, route: &ModelRoute, generation: u64) -> Option<u64> {
        let state = self.lock();
        let last = state.last.as_ref()?;
        (last.route == *route && last.generation == generation)
            .then(|| last.touched_at.elapsed().as_secs())
    }

    /// The price estimate for a full-prefix ping is invalid after a cut.
    pub(crate) fn warm_prefix(
        &self,
        route: &ModelRoute,
        generation: u64,
    ) -> Option<(Instant, Usage)> {
        let state = self.lock();
        let last = state.last.as_ref()?;
        (last.route == *route && last.generation == generation && state.cut_kept.is_none())
            .then_some((last.touched_at, last.usage))
    }

    /// A ping confirms the previous prefix only on a useful read of that same generation.
    pub(crate) fn touch(
        &self,
        route: &ModelRoute,
        generation: u64,
        sent_at: Instant,
        usage: &Usage,
    ) -> bool {
        let mut state = self.lock();
        if state.cut_kept.is_none()
            && let Some(last) = state.last.as_mut()
            && last.route == *route
            && last.generation == generation
            && last.touched_at <= sent_at
            && ttl_hit(
                usage.cache_read_tokens.min(usage.input_tokens),
                last.usage.input_tokens,
            )
        {
            last.touched_at = sent_at;
            return true;
        }
        false
    }

    /// A response arrived: remember it and compare it with the one before.
    fn finish(
        &self,
        route: &ModelRoute,
        usage: &Usage,
        generation: u64,
        started: Instant,
        ended: Instant,
    ) -> Option<CacheObservation> {
        let mut state = self.lock();
        let cut_kept = state.cut_kept.take();
        // No prompt size reported: nothing to compare the next response with.
        let previous = if usage.input_tokens == 0 {
            state.last.take()
        } else {
            state.last.replace(Last {
                route: route.clone(),
                usage: *usage,
                touched_at: ended,
                generation,
            })
        }?;
        if previous.route != *route || usage.input_tokens == 0 {
            return None;
        }
        let gap_secs = u32::try_from(
            started
                .saturating_duration_since(previous.touched_at)
                .as_secs(),
        )
        .unwrap_or(u32::MAX);
        // A compaction since: the history is not the previous one plus new messages, and a
        // cut noted before it (results marked and a compaction in one step) measured a
        // prefix the rewrite replaced.
        if previous.generation != generation {
            return None;
        }
        Some(match cut_kept {
            Some(kept_tokens) => CacheObservation::Cut {
                gap_secs,
                kept_tokens,
                read_tokens: usage.cache_read_tokens,
            },
            None => CacheObservation::Append {
                gap_secs,
                expected_tokens: previous.usage.input_tokens,
                read_tokens: usage.cache_read_tokens,
            },
        })
    }
}

/// Turn loop hook, after a response's usage is known. `started` is when its request went out.
pub(crate) fn observe_response(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
    usage: &Usage,
    started: Instant,
) {
    let Some(obs) = agent.cache_obs.finish(
        route,
        usage,
        agent.compaction_generation(),
        started,
        Instant::now(),
    ) else {
        return;
    };
    let min_cacheable = session.cache_prior(route).min_cacheable_tokens;
    let Some(row) =
        session
            .providers
            .cache_board()
            .observe(&route.provider, &route.model, obs, min_cacheable)
    else {
        return;
    };
    let store = session.store.clone();
    let route = route.clone();
    // Off the turn's path, like the throughput mean.
    tokio::spawn(async move {
        if let Err(err) = store
            .save_cache_evidence(&route.provider, &route.model, row)
            .await
        {
            log::warn!("recording the cache evidence of {route}: {err}");
        }
    });
}
