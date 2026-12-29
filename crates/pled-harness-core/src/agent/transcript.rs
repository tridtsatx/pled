//! Transcript-tail access and per-reader paging into persisted history.

use pled_harness_types::{ContentBlock, Message, TranscriptItem};

use super::{Agent, History};

/// A steer can reserve its own message while the assistant is streaming.
/// Claim the assistant's position at the first cell, not at the last delta.
#[derive(Default)]
pub(crate) struct StreamItems {
    message_seq: Option<u64>,
    index: usize,
}

impl StreamItems {
    pub(crate) fn next(&mut self, agent: &Agent) -> u64 {
        let message = *self.message_seq.get_or_insert_with(|| {
            agent
                .history
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .reserve_seq()
        });
        let seq = crate::transcript::store_item_seq(message, self.index);
        self.index += 1;
        agent
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .reserve_item(seq);
        seq
    }

    pub(crate) async fn persist(
        self,
        session: &crate::session::Session,
        agent: &Agent,
        mut message: Message,
        text_cells: [Option<u64>; 2],
        calls: impl Iterator<Item = u64> + Clone,
    ) -> Result<(), crate::CoreError> {
        let Some(seq) = self.message_seq else {
            return crate::turn::persist_history_message(session, agent, message)
                .await
                .map(|_| ());
        };
        let cells = text_cells.into_iter().flatten().chain(calls);
        // Some transports announce tools out of index order. Keep the order
        // actually shown, without moving a signature-only reasoning prefix.
        if !cells.clone().is_sorted() {
            let start = usize::from(matches!(message.content.first(),
                Some(ContentBlock::Reasoning { text, .. }) if text.is_empty()));
            let mut blocks: Vec<_> = cells.clone().zip(message.content.drain(start..)).collect();
            blocks.sort_unstable_by_key(|(id, _)| *id);
            message
                .content
                .extend(blocks.into_iter().map(|(_, block)| block));
        }
        // Never recycle a position already published to clients, even if the
        // write fails. The next store page simply skips the gap.
        let reservation = History::reserved_message(seq, message);
        session
            .append_agent_message(agent, seq, reservation.message())
            .await?;
        agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .commit_reserved(&reservation);
        let mut transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
        for item_seq in cells {
            transcript.link_message(item_seq, seq);
        }
        Ok(())
    }
}

impl Agent {
    pub(crate) fn seed_history_floor(&self, floor: Option<u64>) {
        self.transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .history_floor = floor;
    }

    /// The store boundary: `seq < floor` are the messages older than the tail.
    pub fn history_floor(&self) -> Option<u64> {
        self.transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .history_floor
    }

    /// Read up to `max_items` transcript items older than the in-memory tail out
    /// of the store, and report whether anything older is left.
    ///
    /// The position is the reader's own: `before_seq` is the oldest item seq
    /// the caller holds. The floor bounds the store read even when the tail
    /// rolls over concurrently. The item cursor can fall inside a message
    /// when a reader kept only its suffix before eviction.
    ///
    /// Messages are the unit the store pages in, but `max_items` is a budget in
    /// items, and one message can project into several items. A page is
    /// therefore never split mid-message: cutting between a `tool_use` and its
    /// `tool_result` would strand a tool call that never resolves, and cutting
    /// anywhere else would either overrun the budget or drop items the next
    /// page could not reproduce. So the last message that does not fit is held
    /// back whole, and the page's oldest item is the first of its message.
    pub async fn load_older_history(
        &self,
        store: &pled_harness_store::Store,
        session_id: &pled_harness_types::SessionId,
        before_seq: Option<u64>,
        max_items: usize,
    ) -> (Vec<TranscriptItem>, bool) {
        let Some(floor) = self
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .history_floor
        else {
            return (Vec::new(), false);
        };
        self.history_before(store, session_id, before_seq, max_items, floor)
            .await
    }

    pub(crate) async fn history_before(
        &self,
        store: &pled_harness_store::Store,
        session_id: &pled_harness_types::SessionId,
        before_seq: Option<u64>,
        max_items: usize,
        floor: u64,
    ) -> (Vec<TranscriptItem>, bool) {
        use std::sync::Arc;

        let mut cursor = before_seq.map_or(floor, |before| {
            let last = crate::transcript::store_item_message_seq(before.saturating_sub(1));
            floor.min(last.map_or(0, |seq| seq + 1))
        });
        let agent_id = self.id();
        let cancelled = match store.cancelled_message_seqs(session_id, &agent_id).await {
            Ok(set) => set,
            Err(error) => {
                log::warn!("cancelled seq lookup failed for {agent_id}: {error}");
                return (Vec::new(), false);
            }
        };
        if max_items == 0 {
            let has_more =
                has_visible_older(store, session_id, &agent_id, before_seq, cursor, &cancelled)
                    .await;
            return (Vec::new(), has_more);
        }

        let mut items: Vec<TranscriptItem> = Vec::new();
        let mut more = true;

        while more && cursor > 0 && items.len() < max_items {
            let want = max_items - items.len();
            // How many messages to ask for. Starts optimistic (one item per
            // message) and shrinks when a message turns out to be wider.
            let mut read_limit = want.min(u32::MAX as usize) as u32;

            loop {
                let rows = match store
                    .load_messages_before(
                        session_id,
                        &agent_id,
                        (cursor != crate::transcript::STORE_END).then_some(cursor),
                        read_limit,
                    )
                    .await
                {
                    Ok(rows) => rows,
                    Err(error) => {
                        log::warn!("history page read failed for {agent_id}: {error}");
                        return (items, false);
                    }
                };
                if rows.is_empty() {
                    more = false;
                    break;
                }

                let raw_len = rows.len() as u64;
                let first_seq = rows[0].seq;
                let tuples: Vec<_> = rows
                    .into_iter()
                    .filter(|row| !cancelled.contains(&row.seq))
                    .map(|row| (row.seq, Arc::new(row.message)))
                    .collect();
                let mut projected = crate::transcript::history_to_items(&agent_id, &tuples);
                if let Some(before) = before_seq {
                    projected.truncate(projected.partition_point(|entry| entry.item.seq < before));
                }

                if projected.len() > want {
                    // Overran the item budget. Re-read proportionally fewer
                    // messages, using the ratio this window just revealed.
                    // Clamping to `read_limit - 1` guarantees termination even
                    // when `load_messages_before` extended backward for a tool pair.
                    let shrunk = ((raw_len * want as u64) / projected.len() as u64).max(1);
                    let shrunk = u32::try_from(shrunk)
                        .unwrap_or(1)
                        .min(read_limit.saturating_sub(1));
                    if shrunk >= 1 && shrunk < read_limit {
                        read_limit = shrunk;
                        continue;
                    }
                    // Cannot shrink: one message (or indivisible tool pair) is
                    // wider than the whole budget. Take it whole — a bounded
                    // overrun beats dropping the message or looping forever.
                } else if projected.is_empty() {
                    // A window of hidden/cancelled messages projects to nothing.
                    // Consume it so the cursor still moves, then read further back.
                    cursor = first_seq;
                    break;
                }

                items.extend(projected.into_iter().map(|entry| entry.item));
                cursor = first_seq;
                break;
            }
        }

        // Later windows are older: put the page in age order, as seqs are.
        items.sort_by_key(|item| item.seq);
        let has_more = if more && cursor > 0 {
            has_visible_older(store, session_id, &agent_id, before_seq, cursor, &cancelled).await
        } else {
            false
        };
        (items, has_more)
    }

    /// Last `limit` transcript items before `before_seq` from the in-memory tail;
    /// older items come from the store (see `load_older_history`).
    pub fn transcript_tail(
        &self,
        before_seq: Option<u64>,
        limit: usize,
    ) -> (Vec<TranscriptItem>, bool) {
        let (items, more, _) = self.tail_page(before_seq, limit);
        (items, more)
    }

    /// Items `>= after_item_seq` when that exact anchor is still in memory and the
    /// resulting delta fits in `limit`; otherwise falls back to the latest `limit` items.
    pub fn transcript_delta_or_tail(
        &self,
        after_item_seq: u64,
        limit: usize,
    ) -> (Vec<TranscriptItem>, bool) {
        let limit = limit.max(1);
        let fallback = {
            let transcript = self.transcript.lock().unwrap_or_else(|p| p.into_inner());
            let mut delta = Vec::new();
            let mut saw_anchor = false;
            let mut has_older_in_memory = false;
            let mut exceeded = false;
            for item in transcript
                .tail
                .iter()
                .rev()
                .filter(|item| transcript.in_memory(item))
            {
                if item.seq < after_item_seq {
                    has_older_in_memory = true;
                    break;
                }
                if delta.len() >= limit {
                    exceeded = true;
                    break;
                }
                if item.seq == after_item_seq {
                    saw_anchor = true;
                }
                delta.push(item.clone());
            }
            if saw_anchor && !exceeded {
                delta.reverse();
                let more = transcript.history_floor.is_some() || has_older_in_memory;
                return (delta, more);
            }
            true
        };
        let _ = fallback;
        self.transcript_tail(None, limit)
    }

    /// Capture the boundary with the cells: a concurrent eviction between the
    /// tail read and the store read must not return the same message twice.
    pub(crate) fn tail_page(
        &self,
        before_seq: Option<u64>,
        limit: usize,
    ) -> (Vec<TranscriptItem>, bool, Option<u64>) {
        let transcript = self.transcript.lock().unwrap_or_else(|p| p.into_inner());
        let mut tail = transcript.tail.iter().rev().filter(|item| {
            before_seq.is_none_or(|before| item.seq < before) && transcript.in_memory(item)
        });
        let mut items: Vec<_> = tail.by_ref().take(limit).cloned().collect();
        items.reverse();
        let floor = transcript.history_floor;
        (items, floor.is_some() || tail.next().is_some(), floor)
    }
}

const OLDER_PROBE_BATCH: u32 = 64;
const MAX_OLDER_PROBE_BATCHES: usize = 64;

/// Check whether at least one visible (non-hidden, non-cancelled) transcript
/// item exists strictly before `cursor` (and before `before_seq`, if given).
/// Bounded by `MAX_OLDER_PROBE_BATCHES * OLDER_PROBE_BATCH` scanned rows.
async fn has_visible_older(
    store: &pled_harness_store::Store,
    session_id: &pled_harness_types::SessionId,
    agent_id: &pled_harness_types::AgentId,
    before_seq: Option<u64>,
    mut probe: u64,
    cancelled: &std::collections::HashSet<u64>,
) -> bool {
    use std::sync::Arc;

    for _ in 0..MAX_OLDER_PROBE_BATCHES {
        if probe == 0 {
            return false;
        }
        let rows = match store
            .load_messages_before(
                session_id,
                agent_id,
                (probe != crate::transcript::STORE_END).then_some(probe),
                OLDER_PROBE_BATCH,
            )
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                log::warn!("history older-probe failed for {agent_id}: {error}");
                return false;
            }
        };
        let Some(first_seq) = rows.first().map(|row| row.seq) else {
            return false;
        };
        let tuples: Vec<_> = rows
            .into_iter()
            .filter(|row| !cancelled.contains(&row.seq))
            .map(|row| (row.seq, Arc::new(row.message)))
            .collect();
        let mut projected = crate::transcript::history_to_items(agent_id, &tuples);
        if let Some(before) = before_seq {
            projected.truncate(projected.partition_point(|entry| entry.item.seq < before));
        }
        if !projected.is_empty() {
            return true;
        }
        if first_seq >= probe {
            return false;
        }
        probe = first_seq;
    }
    true
}
