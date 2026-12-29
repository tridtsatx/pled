//! Helpers for `economy::evaluate`: recent tool-loop shape detection and in-memory
//! pruning of stale `<agent_finished`/`<task_finished` injected messages.

use std::collections::HashSet;
use std::sync::Arc;

use pled_harness_types::{ContentBlock, Message, ModelRoute, Role};

use super::record_cut;
use crate::agent::Agent;
use crate::session::Session;

/// Counts `(tool_steps, prose_replies)` in the recent tail of history so a long
/// tool-only loop can widen the economy's horizon without an explicit hint.
pub(super) fn recent_loop_shape(rows: &[(u64, Arc<Message>)]) -> (u32, u32) {
    const RECENT_ROWS: usize = 32;
    let start = rows.len().saturating_sub(RECENT_ROWS);
    let mut tool_steps = 0u32;
    let mut prose_replies = 0u32;
    for (_, msg) in &rows[start..] {
        if msg.role != Role::Assistant {
            continue;
        }
        let has_tool = msg
            .content
            .iter()
            .any(|b| matches!(b, ContentBlock::ToolUse { .. }));
        let has_text = msg
            .content
            .iter()
            .any(|b| matches!(b, ContentBlock::Text { text } if !text.trim().is_empty()));
        if has_tool {
            tool_steps += 1;
        } else if has_text {
            prose_replies += 1;
        }
    }
    (tool_steps, prose_replies)
}

pub(super) async fn stub_injected_messages(
    session: &Session,
    agent: &Agent,
    seqs: &[u64],
) -> crate::context_breakdown::Stubbed {
    let _writes = agent.message_write_lock.clone().lock_owned().await;
    let target_seqs: HashSet<u64> = seqs.iter().copied().collect();
    let mut results = 0u32;
    let mut before = 0u32;
    let mut after = 0u32;
    let mut first_seq: Option<u64> = None;
    {
        let mut hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        let crate::agent::History {
            messages,
            message_seqs,
            summary,
            estimated_tokens,
            ..
        } = &mut *hist;
        for (message, seq) in messages.iter_mut().zip(message_seqs.iter()) {
            before = before.saturating_add(message.estimate_tokens());
            if target_seqs.contains(seq)
                && let Some(new_msg) =
                    crate::context_breakdown::marks::stub_injected_message(message)
            {
                after = after.saturating_add(new_msg.estimate_tokens());
                *message = Arc::new(new_msg);
                results += 1;
                first_seq = Some(first_seq.map_or(*seq, |first| first.min(*seq)));
            } else {
                after = after.saturating_add(message.estimate_tokens());
            }
        }
        if results > 0 {
            *estimated_tokens = after.saturating_add(
                summary
                    .as_deref()
                    .map(pled_harness_types::estimate_tokens)
                    .unwrap_or(0),
            );
            hist.forget_wire();
            agent.clear_effort_tracking();
        }
    }
    if let Some(seq) = first_seq {
        record_cut(session, agent, seq);
    }
    crate::context_breakdown::Stubbed {
        results,
        freed: before.saturating_sub(after),
        first_seq,
    }
}

/// Logs the combined cut summary cleanly after tool and injected stubs have run.
pub(super) fn log_cut(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
    stubbed: &crate::context_breakdown::Stubbed,
    rewrite: u32,
) {
    log::info!(
        "economy: cut session={} agent={} route={route} results={} freed~{} rewrite~{} first_seq={:?}",
        session.id,
        agent.id(),
        stubbed.results,
        stubbed.freed,
        rewrite,
        stubbed.first_seq
    );
}
