//! A fork owns its stored rows even after the parent is detached or cleared.

use pled_harness_store::{SpawnHistory, StoreError};
use pled_harness_types::{AgentInfo, Message};

use super::Session;
use crate::agent::{Agent, History};

pub(super) fn snapshot(parent: &Agent) -> History {
    let source = parent.history.lock().unwrap_or_else(|p| p.into_inner());
    // Leave room for the brief, without inheriting the parent's wire state.
    let mut messages = Vec::with_capacity(source.messages.len() + 1);
    let mut message_seqs = Vec::with_capacity(source.message_seqs.len() + 1);
    messages.extend_from_slice(&source.messages);
    message_seqs.extend_from_slice(&source.message_seqs);
    History {
        messages,
        message_seqs,
        free_seqs: source.free_seqs.clone(),
        summary: source.summary.clone(),
        summary_upto: source.summary_upto,
        next_seq: source.next_seq,
        estimated_tokens: source.estimated_tokens,
        rewritten: source.rewritten,
        ..History::default()
    }
}

pub(super) async fn persist(
    session: &Session,
    info: &AgentInfo,
    prompt: &str,
    tools: &[String],
    history: &mut History,
) -> Result<(), StoreError> {
    // Sorted, unique seqs: a gap can hide a cancelled admission still in SQLite.
    let seqs = &history.message_seqs;
    let window = seqs.first().zip(seqs.last()).and_then(|(&first, &last)| {
        (!history.rewritten && last - first == (seqs.len() - 1) as u64).then_some(first..=last)
    });
    let brief = history.push(Message::user(prompt));
    let save = |parent_window, rows| {
        let history = SpawnHistory {
            parent_window,
            rows,
            summary: history
                .summary
                .clone()
                .map(|text| (text, history.summary_upto)),
        };
        session
            .store
            .create_agent_with_history(&session.id, info, Some(prompt), tools, history)
    };
    if let Some(window) = window
        && save(Some(window), vec![brief]).await?
    {
        return Ok(());
    }
    // A cut, a gap or an in-flight write makes the live snapshot authoritative.
    save(None, history.rows()).await?;
    Ok(())
}
