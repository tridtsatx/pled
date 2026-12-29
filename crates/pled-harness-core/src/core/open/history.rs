//! Bounded persisted histories for resumed sessions and subagents.

use std::sync::Arc;

use pled_harness_types::SessionId;

use crate::CoreError;

pub(super) const MAIN_HISTORY_PAGES: u64 = 2;
const SUB_HISTORY_PAGES: u64 = 1;
const RESUME_WINDOW_FLOOR: u64 = 128;
const RESUME_WINDOW_CEILING: u64 = 2048;
/// Cap total resumed message bytes so oversized tool outputs cannot pin tens of MiB
/// in `Agent::history` while keeping at least the newest [`MIN_RESUMED_HISTORY_ROWS`].
const MAX_RESUMED_HISTORY_BYTES: usize = 8 * 1024 * 1024;
const MIN_RESUMED_HISTORY_ROWS: usize = 20;

fn approx_value_bytes(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Null => 4,
        serde_json::Value::Bool(_) => 5,
        serde_json::Value::Number(_) => 16,
        serde_json::Value::String(s) => s.len().saturating_add(2),
        serde_json::Value::Array(items) => items
            .iter()
            .fold(2usize, |acc, v| acc.saturating_add(approx_value_bytes(v))),
        serde_json::Value::Object(map) => map.iter().fold(2usize, |acc, (k, v)| {
            acc.saturating_add(k.len())
                .saturating_add(4)
                .saturating_add(approx_value_bytes(v))
        }),
    }
}

fn approx_message_bytes(message: &pled_harness_types::Message) -> usize {
    message.content.iter().fold(64usize, |acc, block| {
        let block_bytes = match block {
            pled_harness_types::ContentBlock::Text { text } => text.len(),
            pled_harness_types::ContentBlock::Reasoning { text, signature } => text
                .len()
                .saturating_add(signature.as_deref().map_or(0, str::len)),
            pled_harness_types::ContentBlock::ToolUse { id, name, input } => id
                .as_str()
                .len()
                .saturating_add(name.len())
                .saturating_add(approx_value_bytes(input)),
            pled_harness_types::ContentBlock::ToolResult {
                call_id, content, ..
            } => call_id.as_str().len().saturating_add(content.len()),
            pled_harness_types::ContentBlock::Image { source } => match source {
                pled_harness_types::ImageSource::Path(path) => path.as_os_str().len(),
                pled_harness_types::ImageSource::Bytes { mime, data } => {
                    mime.len().saturating_add(data.len())
                }
                pled_harness_types::ImageSource::Stored {
                    mime,
                    hash,
                    source_path,
                    ..
                } => mime
                    .len()
                    .saturating_add(hash.len())
                    .saturating_add(source_path.as_deref().map_or(0, str::len)),
                pled_harness_types::ImageSource::Upload { hash, mime, name } => hash
                    .len()
                    .saturating_add(mime.len())
                    .saturating_add(name.len()),
            },
        };
        acc.saturating_add(block_bytes)
    })
}

fn trim_history_rows(
    rows: &mut Vec<(u64, Arc<pled_harness_types::Message>)>,
    max_bytes: usize,
    min_rows: usize,
) {
    let mut total_bytes = 0usize;
    let mut keep_from = rows.len();
    for (idx, (_, message)) in rows.iter().enumerate().rev() {
        let kept = rows.len() - keep_from;
        let msg_bytes = approx_message_bytes(message);
        if kept >= min_rows && total_bytes.saturating_add(msg_bytes) > max_bytes {
            break;
        }
        total_bytes = total_bytes.saturating_add(msg_bytes);
        keep_from = idx;
    }
    if keep_from > 0 {
        rows.drain(..keep_from);
    }
    // A window that opens on the results of a call whose request fell outside
    // it would show the model answers to nothing: it starts at the first row
    // that is not one. The rows left out stay in the store, below the floor.
    let orphans = rows
        .iter()
        .take_while(|(_, message)| message.role == pled_harness_types::Role::Tool)
        .count();
    rows.drain(..orphans);
}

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
    trim_history_rows(
        &mut rows,
        MAX_RESUMED_HISTORY_BYTES,
        MIN_RESUMED_HISTORY_ROWS,
    );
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

#[cfg(test)]
mod tests {
    use pled_harness_types::{CallId, ContentBlock, Message, Role};

    use super::*;

    #[test]
    fn trim_history_rows_caps_bytes_keeps_tail_and_drops_leading_orphans() {
        let big = "a".repeat(2 * 1024 * 1024);
        let mut rows: Vec<(u64, Arc<Message>)> = Vec::new();
        for seq in 0..30u64 {
            let msg = if seq == 8 || seq == 9 {
                Message::new(
                    Role::Tool,
                    vec![ContentBlock::ToolResult {
                        call_id: CallId::new(format!("c{seq}")),
                        content: "ok".into(),
                        is_error: false,
                    }],
                )
            } else if seq < 8 {
                Message::user(big.clone())
            } else {
                Message::user(format!("msg {seq}"))
            };
            rows.push((seq, Arc::new(msg)));
        }

        trim_history_rows(
            &mut rows,
            MAX_RESUMED_HISTORY_BYTES,
            MIN_RESUMED_HISTORY_ROWS,
        );
        assert!(rows.len() >= MIN_RESUMED_HISTORY_ROWS);
        assert_ne!(rows[0].1.role, Role::Tool);
        let total: usize = rows.iter().map(|(_, m)| approx_message_bytes(m)).sum();
        assert!(total <= MAX_RESUMED_HISTORY_BYTES);
        assert_eq!(rows.last().unwrap().0, 29);

        // Even when the newest 20 rows exceed max_bytes, at least min_rows survive
        // (minus any leading orphan tool results).
        let mut huge: Vec<(u64, Arc<Message>)> = (0..25u64)
            .map(|seq| (seq, Arc::new(Message::user(big.clone()))))
            .collect();
        trim_history_rows(&mut huge, 1024, MIN_RESUMED_HISTORY_ROWS);
        assert_eq!(huge.len(), MIN_RESUMED_HISTORY_ROWS);
        assert_eq!(huge[0].0, 5);
    }
}
