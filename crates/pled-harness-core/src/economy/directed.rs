//! The freehand profile's context policy: the model decides, the harness carries it out.
//!
//! No cost formula, no hard ceiling, no idle or delegation moment. After a step the
//! results the model marked become stubs and a compaction it asked for runs; nothing
//! else leaves the history until the provider refuses a request for its size (the
//! overflow path, `compaction::compact_overflow`).

use std::collections::HashSet;
use std::sync::Arc;

use pled_harness_types::CallId;

use super::state::Phase;
use crate::agent::Agent;
use crate::session::Session;

/// After every model step (the history is closed: every `tool_use` answered).
pub(crate) async fn after_step(session: &Arc<Session>, agent: &Arc<Agent>) {
    let (marks, compact) = {
        let mut state = agent.economy.lock(agent.compaction_generation());
        let compact = state.phase == Phase::Requested;
        state.phase = Phase::MidWork;
        (std::mem::take(&mut state.marks), compact)
    };
    if !marks.is_empty() {
        let targets: HashSet<CallId> = marks.into_iter().collect();
        let stubbed = crate::context_breakdown::stub_results(session, agent, &targets).await;
        log::info!(
            "economy: freehand cut session={} agent={} results={} freed~{}",
            session.id,
            agent.id(),
            stubbed.results,
            stubbed.freed
        );
    }
    if compact && let Err(error) = crate::compaction::compact(session, agent).await {
        log::warn!(
            "compaction failed: session={} agent={}: {error}",
            session.id,
            agent.id()
        );
    }
}

#[cfg(test)]
#[path = "directed_tests.rs"]
mod directed_tests;
