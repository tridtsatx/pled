//! The freehand profile's context policy: the model decides, the harness carries it out.
//!
//! No cost formula, no hard ceiling, no idle or delegation moment. After a step the
//! results the model marked become stubs and a compaction it asked for runs; nothing
//! else leaves the history until the provider refuses a request for its size (the
//! overflow path, `compaction::compact_overflow`) or the prompt leaves the next reply
//! no room in the window ([`reply_room`]).

use std::collections::HashSet;
use std::sync::Arc;

use pled_harness_types::CallId;

use super::state::Phase;
use crate::agent::Agent;
use crate::session::Session;

/// After every model step (the history is closed: every `tool_use` answered).
pub(crate) async fn after_step(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &tokio_util::sync::CancellationToken,
) {
    if cancel.is_cancelled() {
        return;
    }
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
    if cancel.is_cancelled() {
        return;
    }
    if compact {
        // The model's own ask is not the user's `/compact`: a span too small to shrink the
        // prompt is not worth a summary.
        match crate::compaction::compact_requested(session, agent, Some(cancel)).await {
            Ok(_) => {}
            Err(crate::CoreError::Provider(pled_harness_provider::ProviderError::Cancelled)) => {
                log::debug!(
                    "compaction cancelled: session={} agent={}",
                    session.id,
                    agent.id()
                );
            }
            Err(error) => {
                log::warn!(
                    "compaction failed: session={} agent={}: {error}",
                    session.id,
                    agent.id()
                );
            }
        }
    } else {
        reply_room(session, agent, cancel).await;
    }
}

/// The window the next reply still fits in: a provider that takes `input + max_tokens`
/// over the window does not refuse the request (so the overflow path never fires), it cuts
/// the reply short, and the retry sends the same prompt again. Folds before that, as an
/// overflow would, once the prompt leaves less room than the last reply took.
async fn reply_room(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &tokio_util::sync::CancellationToken,
) {
    if cancel.is_cancelled() {
        return;
    }
    let route = agent.info().model;
    let window = crate::compaction::context_window(session, &route);
    let estimated = agent
        .history
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .estimated_tokens;
    let (context, _, _) = super::prompt_now(agent, &route, estimated);
    let last_output = agent
        .economy
        .lock(agent.compaction_generation())
        .basis(&route)
        .last_output;
    let limit = window.saturating_sub(last_output.max(crate::compaction::REPLY_RESERVE_TOKENS));
    if limit == 0 || context < limit {
        return;
    }
    match crate::compaction::compact_overflow(session, agent, &route, context, cancel).await {
        Ok(_) => {}
        Err(crate::CoreError::Provider(pled_harness_provider::ProviderError::Cancelled)) => {
            log::debug!(
                "compaction for the reply's room cancelled: session={} agent={}",
                session.id,
                agent.id()
            );
        }
        Err(error) => {
            log::warn!(
                "compaction for the reply's room failed: session={} agent={}: {error}",
                session.id,
                agent.id()
            );
        }
    }
}

#[cfg(test)]
#[path = "directed_tests.rs"]
mod directed_tests;
