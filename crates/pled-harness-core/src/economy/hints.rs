//! The host side of the `context` tool and of plan milestones: what the model says
//! about its context becomes per-agent state the next evaluation reads.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::ops::RangeInclusive;

use pled_harness_tools::{ContextHint, ToolError};
use pled_harness_types::{CallId, Plan, PlanStatus};

use super::state::Phase;
use super::{counter, handles};
use crate::agent::Agent;
use crate::session::Session;

/// Handles named in a refusal before "…".
const MAX_UNKNOWN_LISTED: usize = 8;

/// The next free tool-result handle of `agent` (read from its history once).
pub(crate) fn next_handle(agent: &Agent) -> u32 {
    let generation = agent.compaction_generation();
    let known = agent.economy.lock(generation).next_handle;
    let from_history = match known {
        Some(_) => None,
        None => Some(handles::next_after(
            &agent
                .history
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .messages,
        )),
    };
    let mut state = agent.economy.lock(generation);
    let next = state.next_handle.get_or_insert(from_history.unwrap_or(1));
    let handle = *next;
    *next = next.saturating_add(1);
    handle
}

/// Record one `context` hint of `agent`; the reply goes back to the model.
pub(crate) fn hint(
    session: &Session,
    agent: &Agent,
    hint: ContextHint,
) -> Result<String, ToolError> {
    let route = agent.info().model;
    if !super::takes_hints(session, agent) {
        return Err(ToolError::invalid(format!(
            "context hints are off for {route}: the harness manages its context by rules"
        )));
    }
    let generation = agent.compaction_generation();
    match hint {
        ContextHint::Mark(specs) => {
            let parsed: Vec<(&str, Option<RangeInclusive<u32>>)> = specs
                .iter()
                .map(|s| (s.as_str(), handles::parse_spec(s)))
                .collect();
            let hits: Vec<(u32, CallId)> = {
                let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
                handles::tagged(&hist.messages)
                    .filter(|(h, _)| {
                        parsed
                            .iter()
                            .any(|(_, r)| r.as_ref().is_some_and(|r| r.contains(h)))
                    })
                    .map(|(h, id)| (h, id.clone()))
                    .collect()
            };
            let missing: Vec<&str> = parsed
                .iter()
                .filter(|(_, r)| {
                    r.as_ref()
                        .is_none_or(|r| !hits.iter().any(|(h, _)| r.contains(h)))
                })
                .map(|(s, _)| *s)
                .take(MAX_UNKNOWN_LISTED)
                .collect();
            let added = agent
                .economy
                .lock(generation)
                .mark(hits.into_iter().map(|(_, id)| id));
            let when = if super::is_freehand(session, agent) {
                "they become stubs when the step ends."
            } else {
                "cut when it pays off."
            };
            let mut reply = format!("Marked {added} result(s); {when}");
            if !missing.is_empty() {
                let _ = write!(
                    reply,
                    " Not in the history (compacted, or not a handle): {}.",
                    missing.join(", ")
                );
            }
            if let Some(cut) = super::evaluate::pending_cut(session, agent, &route) {
                let _ = write!(
                    reply,
                    " Next cut at c{:02}: {} rewrite",
                    cut.handle,
                    counter::short(cut.rewrite)
                );
                match cut.pays_after {
                    Some(n) => {
                        let _ = write!(reply, ", pays off after ~{n} calls.");
                    }
                    None => reply.push_str(", does not pay off yet."),
                }
            }
            Ok(reply)
        }
        ContextHint::Remaining(calls) => {
            let mut state = agent.economy.lock(generation);
            state.remaining = Some((calls, state.requests));
            Ok(format!("Noted: about {calls} more call(s)."))
        }
        ContextHint::Compact => {
            agent.economy.lock(generation).phase = Phase::Requested;
            Ok(if super::is_freehand(session, agent) {
                "Noted: the history is compacted when the step ends."
            } else {
                "Noted: the history is compacted when it pays off."
            }
            .to_string())
        }
        ContextHint::Boundary => {
            boundary(agent);
            Ok("Noted: subtask boundary.".to_string())
        }
    }
}

/// A subtask ended: λ drops for the next evaluation and the newest message becomes a
/// cache milestone.
fn boundary(agent: &Agent) {
    let last_seq = agent
        .history
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .message_seqs
        .last()
        .copied();
    let mut state = agent.economy.lock(agent.compaction_generation());
    if state.phase == Phase::MidWork {
        state.phase = Phase::Boundary;
    }
    if let Some(seq) = last_seq {
        state.milestone(seq);
    }
}

/// `plan` changed through `agent`: an item that became done is a subtask boundary.
pub(crate) fn on_plan_change(agent: &Agent, before: &Plan, after: &Plan) {
    let done_before: HashSet<&str> = before
        .items
        .iter()
        .filter(|i| i.status == PlanStatus::Done)
        .map(|i| i.id.as_str())
        .collect();
    if after
        .items
        .iter()
        .any(|i| i.status == PlanStatus::Done && !done_before.contains(i.id.as_str()))
    {
        boundary(agent);
    }
}
