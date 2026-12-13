//! Bounded persisted histories for resumed sessions and subagents.

use std::sync::Arc;

use pled_harness_types::SessionId;

use crate::CoreError;

pub(super) const MAIN_HISTORY_PAGES: u64 = 2;
const SUB_HISTORY_PAGES: u64 = 1;
const RESUME_WINDOW_FLOOR: u64 = 128;
const RESUME_WINDOW_CEILING: u64 = 2048;

pub(super) fn resume_window(history_page: u32, pages: u64) -> u64 {
    (history_page as u64)
        .saturating_mul(pages)
        .clamp(RESUME_WINDOW_FLOOR, RESUME_WINDOW_CEILING)
}

pub(super) struct HydratedHistory {
    pub(super) history: crate::agent::History,
    /// What the transcript shows: the same window of the stored conversation, but not cut at
    /// the summary. Messages a compaction folded are gone from the model's context, not from
    /// the chat; without this a resumed session showed only what survived the fold.
    pub(super) ui_rows: Vec<(u64, Arc<pled_harness_types::Message>)>,
}

/// The stored messages after `after`, at most `window`, without cancelled admissions and
/// starting on a row that is not the result of a call whose request fell outside the window.
async fn window_rows(
    store: &pled_harness_store::Store,
    session_id: &SessionId,
    agent_id: &pled_harness_types::AgentId,
    after: Option<u64>,
    window: u64,
) -> Result<Vec<(u64, Arc<pled_harness_types::Message>)>, CoreError> {
    let page = store
        .load_messages_after(session_id, agent_id, after, window as u32)
        .await?;
    let cancelled_seqs = store.cancelled_message_seqs(session_id, agent_id).await?;
    let mut rows: Vec<(u64, Arc<pled_harness_types::Message>)> = page
        .rows
        .into_iter()
        .filter(|row| !cancelled_seqs.contains(&row.seq))
        .map(|row| (row.seq, Arc::new(row.message)))
        .collect();
    if page.has_more && rows.len() > window as usize {
        rows.drain(..rows.len() - window as usize);
    }
    // A window that opens on the results of a call whose request fell outside
    // it would show the model answers to nothing: it starts at the first row
    // that is not one. The rows left out stay in the store, below the floor.
    let orphans = rows
        .iter()
        .take_while(|(_, message)| message.role == pled_harness_types::Role::Tool)
        .count();
    rows.drain(..orphans);
    Ok(rows)
}

pub(super) async fn hydrate_agent_history(
    store: &pled_harness_store::Store,
    session_id: &SessionId,
    agent_id: &pled_harness_types::AgentId,
    compaction: Option<(String, u64)>,
    window: u64,
    prompt: Option<String>,
) -> Result<HydratedHistory, CoreError> {
    let (summary, upto_seq) = match compaction {
        Some((summary, upto_seq)) => (Some(summary), Some(upto_seq)),
        None => (None, None),
    };
    let max_seq = store.max_message_seq(session_id, agent_id).await?;
    let tail_start = max_seq.map(|max_seq| max_seq.saturating_sub(window.saturating_sub(1)));
    let after = match (tail_start, upto_seq) {
        (Some(tail_start), Some(upto_seq)) => Some(tail_start.max(upto_seq)),
        (tail_start, upto_seq) => tail_start.or(upto_seq),
    }
    .filter(|seq| *seq > 0);
    let mut rows = window_rows(store, session_id, agent_id, after, window).await?;
    // The window the compaction cut off is still on the chat's screen.
    let ui_rows = match (tail_start, upto_seq) {
        (Some(tail_start), Some(upto_seq)) if upto_seq > tail_start => {
            window_rows(
                store,
                session_id,
                agent_id,
                Some(tail_start).filter(|seq| *seq > 0),
                window,
            )
            .await?
        }
        _ => rows.clone(),
    };
    let mut next_seq = max_seq
        .map(|seq| seq.saturating_add(1))
        .or_else(|| upto_seq.map(|upto_seq| upto_seq.saturating_add(1)))
        .unwrap_or(0);
    // Only an agent with no message rows at all stands in its prompt: one whose
    // rows were all cancelled (an interrupted, unanswered brief) keeps them out
    // of the model's context, and re-adding the prompt would bring the
    // interrupted message back under a new seq that no cancellation names.
    if max_seq.is_none()
        && let Some(prompt) = &prompt
    {
        // The prompt is a real message of this agent: it takes the seq the next
        // persisted message would, and moves the cursor past it. Parking it on
        // seq 0 instead left the cursor pointing back at it, and the agent's
        // first answer then overwrote the prompt it was answering.
        rows.push((
            next_seq,
            Arc::new(pled_harness_types::Message::user(prompt)),
        ));
        next_seq = next_seq.saturating_add(1);
    }
    // A window that does not reach the start lost the agent's task with it
    // (a subagent's brief is its first message): the brief leads whatever
    // stands for the messages before the window, unless the window holds it.
    let summary = match prompt {
        Some(prompt)
            if after.is_some()
                && !rows.iter().any(|(_, message)| {
                    message.role == pled_harness_types::Role::User && message.text() == prompt
                }) =>
        {
            let earlier = summary
                .as_deref()
                .unwrap_or("(the earlier messages are not loaded)");
            Some(format!(
                "Your original task:\n{prompt}\n\nSince then:\n{earlier}"
            ))
        }
        Some(_) | None => summary,
    };
    let estimated_tokens = rows
        .iter()
        .map(|(_, message)| message.estimate_tokens())
        .sum::<u32>()
        .saturating_add(
            summary
                .as_deref()
                .map(pled_harness_types::estimate_tokens)
                .unwrap_or(0),
        );
    let history = crate::agent::History {
        message_seqs: rows.iter().map(|(seq, _)| *seq).collect(),
        free_seqs: Default::default(),
        messages: rows.iter().map(|(_, message)| message.clone()).collect(),
        next_seq,
        summary,
        summary_upto: upto_seq.unwrap_or(0),
        estimated_tokens,
        ..Default::default()
    };
    Ok(HydratedHistory { history, ui_rows })
}

/// A subagent's history as resume loads it: the compaction summary plus the
/// newest window of messages. Also what `agent send` reloads for a finished
/// subagent, whose in-memory history was dropped when it reported.
pub(crate) async fn load_subagent_history(
    store: &pled_harness_store::Store,
    session_id: &SessionId,
    agent_id: &pled_harness_types::AgentId,
    prompt: Option<String>,
    history_page: u32,
) -> Result<crate::agent::History, CoreError> {
    let compaction = store.load_compaction(session_id, agent_id).await?;
    let hydrated = hydrate_agent_history(
        store,
        session_id,
        agent_id,
        compaction,
        resume_window(history_page, SUB_HISTORY_PAGES),
        prompt,
    )
    .await?;
    Ok(hydrated.history)
}
