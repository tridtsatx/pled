//! What one agent's economy remembers between requests: the model's hints (marks,
//! remaining work, a compaction request, subtask boundaries), the last request it sent,
//! and the cuts applied since the last compaction. Everything is capped and lives as
//! long as the agent; a compaction (a new generation) drops marks, milestones and cuts.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use pled_harness_types::{CallId, ModelRoute};

use super::stats::Stats;

/// Pending marks one agent may hold; the oldest goes first.
pub(crate) const MAX_MARKS: usize = 256;
/// Subtask boundaries remembered as cache milestones.
pub(crate) const MAX_MILESTONES: usize = 8;

/// Where the work stands, for λ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    MidWork,
    /// A subtask just ended (a plan item done, or the model said so).
    Boundary,
    /// The model asked for a compaction.
    Requested,
}

/// The last request this agent sent.
#[derive(Clone, Debug)]
pub(crate) struct LastRequest {
    pub route: ModelRoute,
    /// Messages it carried (the wire list).
    pub messages: usize,
    /// Estimated tokens (`chars/4`) of its system prompt and tool schemas, and of the
    /// whole request.
    pub overhead_estimate: u32,
    pub estimate: u32,
    /// Sent prompt in provider tokens, estimated until usage arrives.
    pub reusable: u32,
}

#[derive(Debug)]
pub(crate) struct State {
    /// The compaction generation the marks, milestones and cuts belong to.
    generation: u64,
    pub marks: VecDeque<CallId>,
    /// `(requests left, request count when it was said)`.
    pub remaining: Option<(u32, u32)>,
    pub phase: Phase,
    /// Message seqs that ended a subtask, newest last.
    pub milestones: VecDeque<u64>,
    /// Seq of the earliest message a cut changed since the last compaction: where the
    /// provider's reasoning stops matching the history (`economy::mid_edit_point`).
    pub first_cut: Option<u64>,
    /// Requests this agent sent, and those of the running turn.
    pub requests: u32,
    pub turn_requests: u32,
    /// No single route owns a turn that switched models halfway through.
    pub mixed_turn: bool,
    pub last: Option<LastRequest>,
    /// Prompt tokens of the last request, its output, and the growth per request (EWMA).
    pub last_prompt: u32,
    pub last_output: u32,
    /// The part of `last_output` the provider reported as thinking (0 when it does not).
    pub last_reasoning: u32,
    pub growth: u32,
    /// Cache-read share of the last request's prompt, in percent.
    pub last_hit_pct: Option<u8>,
    /// Provider tokens per estimated token, from the last request whose usage came
    /// back: how far `chars/4` is off for this agent's language and code. Belongs to
    /// `last`'s route (read it through [`State::basis`]).
    pub density: Option<f64>,
    /// The density each route showed in this agent's requests, newest last: what a
    /// switch back to a route starts from instead of another model's tokenizer.
    densities: VecDeque<(ModelRoute, f64)>,
    /// What the turn about to start will send to `route` besides the history (system
    /// prompt and tool definitions, estimated): the overhead of a route this agent has
    /// not sent a request to yet (a resumed session, a model switch).
    pub prospect: Option<(ModelRoute, u32)>,
    /// The next tool-result handle; `None` until read from the history.
    pub next_handle: Option<u32>,
    /// A forced compaction found nothing it could fold or shake, and said so: once per
    /// generation, not on every step the prompt stays over its ceiling.
    pub ceiling_stuck: bool,
    /// Do not re-try optional (`Verdict::Compact`) compaction until `requests` reaches this.
    pub compact_cooldown_until: u32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            generation: 0,
            marks: VecDeque::new(),
            remaining: None,
            phase: Phase::MidWork,
            milestones: VecDeque::new(),
            first_cut: None,
            requests: 0,
            turn_requests: 0,
            mixed_turn: false,
            last: None,
            last_prompt: 0,
            last_output: 0,
            last_reasoning: 0,
            growth: DEFAULT_GROWTH,
            last_hit_pct: None,
            density: None,
            densities: VecDeque::new(),
            prospect: None,
            next_handle: None,
            ceiling_stuck: false,
            compact_cooldown_until: 0,
        }
    }
}

/// Tokens a request adds before anything was measured.
pub(crate) const DEFAULT_GROWTH: u32 = 2_000;
/// Routes whose density one agent remembers; the oldest goes first.
pub(crate) const MAX_DENSITIES: usize = 8;
/// Provider tokens per estimated token on a route nothing is known about: the estimate
/// as it stands (the one scale every cache, price and window check starts from).
pub(crate) const DEFAULT_DENSITY: f64 = 1.0;

/// What sizes the next request to one route: measured on that route when this agent has
/// sent to it, else what is known of it, else defaults. Never another route's
/// measurement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Basis {
    /// Estimated tokens of the system prompt and tools; `None` when nothing says.
    pub overhead: Option<u32>,
    pub density: f64,
    pub growth: u32,
    pub last_output: u32,
    pub last_reasoning: u32,
}

impl State {
    /// Drop what a compaction made moot.
    fn sync(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.marks.clear();
            self.milestones.clear();
            self.first_cut = None;
            self.ceiling_stuck = false;
            self.compact_cooldown_until = 0;
            if let Some(last) = &mut self.last {
                last.messages = 0;
                last.reusable =
                    (f64::from(last.overhead_estimate) * self.density.unwrap_or(1.0)) as u32;
            }
            self.phase = Phase::MidWork;
        }
    }

    /// The sizing inputs for a request to `route` ([`Basis`]). All of the economy's
    /// readers go through here, so a route the last request did not go to is not sized by
    /// that request's tokenizer, prompt or reply.
    pub fn basis(&self, route: &ModelRoute) -> Basis {
        match &self.last {
            Some(last) if last.route == *route => Basis {
                overhead: Some(last.overhead_estimate),
                density: self.density.unwrap_or(DEFAULT_DENSITY),
                growth: self.growth,
                last_output: self.last_output,
                last_reasoning: self.last_reasoning,
            },
            other => Basis {
                // The other route's system prompt is the nearest stand-in when the
                // turn start could not estimate this one's.
                overhead: self
                    .prospect
                    .as_ref()
                    .filter(|(prospect, _)| prospect == route)
                    .map(|(_, overhead)| *overhead)
                    .or_else(|| other.as_ref().map(|last| last.overhead_estimate)),
                density: self.known_density(route).unwrap_or(DEFAULT_DENSITY),
                growth: DEFAULT_GROWTH,
                last_output: 0,
                last_reasoning: 0,
            },
        }
    }

    pub fn known_density(&self, route: &ModelRoute) -> Option<f64> {
        self.densities
            .iter()
            .find_map(|(known, density)| (known == route).then_some(*density))
    }

    /// `route` showed `density` in the request just answered.
    pub fn remember_density(&mut self, route: &ModelRoute, density: f64) {
        self.densities.retain(|(known, _)| known != route);
        if self.densities.len() == MAX_DENSITIES {
            self.densities.pop_front();
        }
        self.densities.push_back((route.clone(), density));
    }

    /// The agent's requests move to `route`: what the previous route measured goes, what
    /// is known of `route` stays. Counts of the turn are the caller's.
    pub fn switch_to(&mut self, route: &ModelRoute) {
        self.remaining = None;
        self.last_prompt = 0;
        self.last_output = 0;
        self.last_reasoning = 0;
        self.density = self.known_density(route);
        self.growth = DEFAULT_GROWTH;
        self.compact_cooldown_until = 0;
    }

    pub fn mark(&mut self, calls: impl IntoIterator<Item = CallId>) -> usize {
        let mut added = 0;
        for call in calls {
            if self.marks.contains(&call) {
                continue;
            }
            if self.marks.len() == MAX_MARKS {
                self.marks.pop_front();
            }
            self.marks.push_back(call);
            added += 1;
        }
        added
    }

    pub fn milestone(&mut self, seq: u64) {
        if self.milestones.back() == Some(&seq) {
            return;
        }
        if self.milestones.len() == MAX_MILESTONES {
            self.milestones.pop_front();
        }
        self.milestones.push_back(seq);
    }

    /// A cut changed the history from message `seq` on; only the earliest one matters.
    pub fn record_cut(&mut self, seq: u64) {
        self.first_cut = Some(self.first_cut.map_or(seq, |first| first.min(seq)));
    }

    /// The model's estimate of requests left, counted down by the requests sent since.
    pub fn remaining_hint(&self) -> Option<u32> {
        self.remaining
            .map(|(left, at)| left.saturating_sub(self.requests.saturating_sub(at)))
            .filter(|left| *left > 0)
    }
}

/// Per-agent slot. `stats` is the project's history, loaded once for the main agent.
#[derive(Default)]
pub(crate) struct AgentEconomy {
    state: Mutex<State>,
    pub(crate) stats: tokio::sync::OnceCell<Arc<Stats>>,
}

impl AgentEconomy {
    /// The state as of compaction `generation`.
    pub(crate) fn lock(&self, generation: u64) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.sync(generation);
        state
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod state_tests;
