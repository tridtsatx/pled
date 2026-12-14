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
    pub growth: u32,
    /// Cache-read share of the last request's prompt, in percent.
    pub last_hit_pct: Option<u8>,
    /// Provider tokens per estimated token, from the last request whose usage came
    /// back: how far `chars/4` is off for this agent's language and code.
    pub density: Option<f64>,
    /// The next tool-result handle; `None` until read from the history.
    pub next_handle: Option<u32>,
    /// A forced compaction found nothing it could fold or shake, and said so: once per
    /// generation, not on every step the prompt stays over its ceiling.
    pub ceiling_stuck: bool,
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
            growth: DEFAULT_GROWTH,
            last_hit_pct: None,
            density: None,
            next_handle: None,
            ceiling_stuck: false,
        }
    }
}

/// Tokens a request adds before anything was measured.
pub(crate) const DEFAULT_GROWTH: u32 = 2_000;

impl State {
    /// Drop what a compaction made moot.
    fn sync(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.marks.clear();
            self.milestones.clear();
            self.first_cut = None;
            self.ceiling_stuck = false;
            if let Some(last) = &mut self.last {
                last.messages = 0;
                last.reusable =
                    (f64::from(last.overhead_estimate) * self.density.unwrap_or(1.0)) as u32;
            }
            self.phase = Phase::MidWork;
        }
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
