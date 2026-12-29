//! What the context window is made of (`Request::ContextBreakdown`) and the one
//! thing a client can do about it (`Request::PruneContext`).
//!
//! The breakdown is computed on request from the session's own prompt pieces and
//! history: a local estimate, no model call, nothing cached. Prune marks are
//! heuristics ([`marks`]); pruning replaces the marked tool results with the stubs
//! compaction's mechanical shake uses.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use pled_harness_types::{AgentId, CallId, ContextBreakdown, Message, estimate_tokens};

use crate::CoreError;
use crate::agent::Agent;
use crate::compaction::{cached_prefix, shake_calls};
use crate::session::Session;

mod build;
pub(crate) mod marks;

use build::{HistoryParts, PromptParts, build_with_milestones};

/// The main agent's context as its next request would carry it.
pub(crate) async fn breakdown(session: &Arc<Session>) -> Result<ContextBreakdown, CoreError> {
    let agent = session
        .main_agent()
        .ok_or_else(|| CoreError::AgentNotFound(AgentId::main()))?;
    let route = agent.info().model;
    // The frozen prompt renders only after a request went out; before that the
    // static rules and the tools are all there is to count.
    let prefix = cached_prefix(session, &agent, &route).await;
    let defs = match &prefix {
        Some(p) => p.prefix.tools.clone(),
        None => session.offered_tools(&agent).definitions(),
    };
    let prompt = PromptParts {
        system_static: match &prefix {
            Some(p) => p.prefix.system_static.as_str(),
            None => crate::prompt::system_static(session.profile_pin(&agent).prompt),
        },
        dynamic: prefix.as_ref().map(|p| p.prefix.system_dynamic.as_str()),
        tool_names: defs.iter().map(|d| d.name.as_str()).collect(),
        tool_tokens: defs
            .iter()
            .fold(0, |sum, d| sum.saturating_add(d.estimate_tokens())),
    };
    let (rows, summary, wire_len) = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        (hist.rows(), hist.summary.clone(), hist.wire_len)
    };
    let milestone_tokens = crate::economy::milestone_tokens(session, &agent, &route);
    Ok(build_with_milestones(
        &prompt,
        &HistoryParts {
            summary: summary.as_deref(),
            rows: &rows,
            wire_len,
        },
        &model_marks(&agent),
        &milestone_tokens,
    ))
}

/// The results the agent itself marked stale (`context` tool) and no cut has used yet.
fn model_marks(agent: &Agent) -> Vec<CallId> {
    let generation = agent.compaction_generation();
    let state = agent.economy.lock(generation);
    state.marks.iter().cloned().collect()
}

/// Replaces the marked tool results, except the ids in `keep`, with stubs. Returns the
/// results replaced and the estimated tokens that freed.
///
/// Refused while the main agent runs a turn: the history it is reading must not change
/// under it, and the cache it is building would restart mid-request. Held turn lock
/// plus the message write lock keep a new turn and a new message out until it is done.
/// Like compaction's shake the stubs live in memory only: a daemon restart reloads the
/// stored originals.
pub(crate) async fn prune(
    session: &Arc<Session>,
    keep: &[String],
) -> Result<(u32, u32), CoreError> {
    let agent = session
        .main_agent()
        .ok_or_else(|| CoreError::AgentNotFound(AgentId::main()))?;
    let _turn = agent.turn_lock.try_lock().map_err(|_| {
        CoreError::Invalid("a turn is running; prune once it has ended".to_string())
    })?;
    let rows = agent
        .history
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .rows();
    let calls = marks::collect(&rows);
    let targets: HashSet<CallId> = marks::marked(&rows, &calls)
        .into_keys()
        .chain(model_marks(&agent))
        .filter(|id| !keep.iter().any(|kept| *kept == format!("t:{id}")))
        .collect();
    let stubbed = stub_results(session, &agent, &targets).await;
    Ok((stubbed.results, stubbed.freed))
}

/// What [`stub_results`] did.
pub(crate) struct Stubbed {
    pub results: u32,
    /// Estimated tokens freed.
    pub freed: u32,
    /// Seq of the first message it changed.
    pub first_seq: Option<u64>,
}

/// Replace the results of `targets` in `agent`'s history with stubs (see
/// [`shake_calls`]). The caller owns the turn (holds its lock, or is the turn between
/// steps with every `tool_use` answered); this takes the message write lock so no new
/// message lands mid-rewrite. Like compaction's shake the stubs live in memory only: a
/// daemon restart reloads the stored originals.
pub(crate) async fn stub_results(
    session: &Session,
    agent: &Agent,
    targets: &HashSet<CallId>,
) -> Stubbed {
    let none = Stubbed {
        results: 0,
        freed: 0,
        first_seq: None,
    };
    if targets.is_empty() {
        return none;
    }
    let _writes = agent.message_write_lock.clone().lock_owned().await;
    let rows = agent
        .history
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .rows();
    let messages: Vec<Arc<Message>> = rows.iter().map(|(_, m)| m.clone()).collect();
    let outcome = shake_calls(&messages, targets);
    if outcome.results == 0 {
        return none;
    }
    let before = messages_tokens(&messages);
    let after = messages_tokens(&outcome.messages);
    let first = rows
        .iter()
        .zip(&outcome.messages)
        .position(|((_, old), new)| !Arc::ptr_eq(old, new));
    let first_seq = first.map(|i| rows[i].0);
    let rewritten: HashMap<u64, Arc<Message>> = rows
        .iter()
        .map(|(seq, _)| *seq)
        .zip(outcome.messages)
        .collect();

    let mut hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
    let crate::agent::History {
        messages,
        message_seqs,
        summary,
        estimated_tokens,
        ..
    } = &mut *hist;
    for (message, seq) in messages.iter_mut().zip(message_seqs.iter()) {
        if let Some(new) = rewritten.get(seq) {
            *message = new.clone();
        }
    }
    *estimated_tokens = messages_tokens(messages)
        .saturating_add(summary.as_deref().map(estimate_tokens).unwrap_or(0));
    // The prompt changed from the first replaced result on: nothing of it is cached for sure.
    hist.forget_wire();
    drop(hist);
    agent.clear_effort_tracking();
    if let Some(seq) = first_seq {
        // The provider's reasoning after `seq` no longer matches (`economy::mid_edit_point`),
        // and the next response tells how much of the kept prefix its cache still had
        // (`cache_profile::observe`, fed by `record_cut`).
        crate::economy::evaluate::record_cut(session, agent, seq);
    }
    Stubbed {
        results: outcome.results as u32,
        freed: before.saturating_sub(after),
        first_seq,
    }
}

fn messages_tokens(messages: &[Arc<Message>]) -> u32 {
    messages
        .iter()
        .fold(0, |sum, m| sum.saturating_add(m.estimate_tokens()))
}
