//! The project's past sessions, as the economy reads them: typical requests per user
//! turn and per subagent, the user's think time between turns, how long subagents ran.
//! Loaded once per main agent from the store (capped query), owned by it, dropped
//! with it.

use std::collections::HashMap;
use std::sync::Arc;

use pled_harness_store::economy::EconomySamples;

use crate::agent::Agent;
use crate::session::Session;

/// Messages and subagents read from the store per project.
const SAMPLE_LIMIT: u32 = 4_000;

#[derive(Debug, Default)]
pub(crate) struct Stats {
    /// Median model requests per user turn, by provider/model.
    requests_per_turn: HashMap<String, u32>,
    /// Think times between turns, seconds, ascending.
    think_secs: Vec<u64>,
    /// Per `provider/model`: run lengths in seconds (ascending) and median requests.
    subagents: HashMap<String, (Vec<u64>, Option<u32>)>,
}

fn median(mut v: Vec<u32>) -> Option<u32> {
    // Three is the smallest sample whose median resists a single outlier.
    v.retain(|n| *n > 0);
    if v.len() < 3 {
        return None;
    }
    let middle = v.len() / 2;
    Some(*v.select_nth_unstable(middle).1)
}

impl Stats {
    pub(crate) fn from_samples(samples: EconomySamples) -> Self {
        let mut think_secs: Vec<u64> = samples.think_ms.iter().map(|ms| ms / 1_000).collect();
        think_secs.sort_unstable();
        let subagents = samples
            .subagents
            .into_iter()
            .map(|(model, runs)| {
                let mut secs: Vec<u64> = runs.iter().map(|(ms, _)| ms / 1_000).collect();
                secs.sort_unstable();
                let requests = median(runs.iter().map(|(_, n)| *n).collect());
                (model, (secs, requests))
            })
            .collect();
        Self {
            requests_per_turn: samples
                .requests_per_turn
                .into_iter()
                .filter_map(|(model, turns)| Some((model, median(turns)?)))
                .collect(),
            think_secs,
            subagents,
        }
    }

    pub(crate) fn requests_per_turn(&self, model: &str) -> Option<u32> {
        self.requests_per_turn.get(model).copied()
    }

    /// Share of past think times longer than `ttl_secs`; `None` without samples.
    pub(crate) fn p_think_longer(&self, ttl_secs: u64) -> Option<f64> {
        if self.think_secs.is_empty() {
            return None;
        }
        let shorter = self.think_secs.partition_point(|s| *s <= ttl_secs);
        Some((self.think_secs.len() - shorter) as f64 / self.think_secs.len() as f64)
    }

    /// Past run lengths (seconds, ascending) of subagents on `model`.
    pub(crate) fn subagent_secs(&self, model: &str) -> &[u64] {
        self.subagents.get(model).map_or(&[], |(secs, _)| secs)
    }

    pub(crate) fn subagent_requests(&self, model: &str) -> Option<u32> {
        self.subagents.get(model).and_then(|(_, n)| *n)
    }
}

pub(crate) async fn record_turn(
    session: &Session,
    agent: &Agent,
    turn: &pled_harness_types::TurnId,
) {
    let (route, requests) = {
        let state = agent.economy.lock(agent.compaction_generation());
        let Some(last) = &state.last else { return };
        if state.mixed_turn || state.turn_requests == 0 {
            return;
        }
        (last.route.to_string(), state.turn_requests)
    };
    if let Err(error) = session
        .store
        .record_economy_turn(&session.id, turn, route, requests)
        .await
    {
        log::warn!("economy: cannot save turn sample: {error}");
    }
}

/// The project's stats, held by the main agent (loaded on first use; empty when the
/// store fails or there is no main agent).
pub(crate) async fn load(session: &Session) -> Arc<Stats> {
    let Some(main) = session.main_agent() else {
        return Arc::default();
    };
    stats_of(session, &main).await
}

async fn stats_of(session: &Session, main: &Agent) -> Arc<Stats> {
    main.economy
        .stats
        .get_or_init(|| async {
            let cwd = session.meta().cwd.to_string_lossy().to_string();
            match session.store.economy_samples(&cwd, SAMPLE_LIMIT).await {
                Ok(samples) => Arc::new(Stats::from_samples(samples)),
                Err(error) => {
                    log::warn!("economy: project samples unavailable: {error}");
                    Arc::default()
                }
            }
        })
        .await
        .clone()
}

#[cfg(test)]
#[path = "stats_tests.rs"]
mod stats_tests;
