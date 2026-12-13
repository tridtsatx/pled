//! A cell can stream before it has a store row. Link it when the write lands,
//! not when the item counter advances (notices, steers and gaps break that link).

use super::{AgentId, Arc, Message, TranscriptItem, TranscriptState, history_to_items};

// Not a SQLite integer: translate to an unbounded read, never cast to i64.
pub(crate) const STORE_END: u64 = u64::MAX;

impl TranscriptState {
    pub(crate) fn seed_from_store(&mut self, next_seq: u64) {
        self.history_floor = (next_seq > 0).then_some(next_seq);
        let gap = super::store_item_seq(next_seq, 0) - super::MESSAGE_SLOTS;
        self.next_item_seq = self.next_item_seq.max(gap);
    }

    pub(crate) fn from_rows(agent: &AgentId, rows: &[(u64, Arc<Message>)], cap: usize) -> Self {
        let mut state = Self::new(cap);
        let start = rows.len().saturating_sub(cap);
        let tail = &rows[start..];
        state.seed_from_store(tail.first().map_or_else(
            || rows.last().map_or(0, |(seq, _)| seq.saturating_add(1)),
            |(seq, _)| *seq,
        ));
        for entry in history_to_items(agent, tail) {
            state.upsert_message(entry.item, entry.message_seq);
        }
        state
    }

    pub(crate) fn reserve_item(&mut self, seq: u64) {
        self.pending_item_seqs.insert(seq);
        self.next_item_seq = self.next_item_seq.max(seq.saturating_add(1));
    }

    pub(crate) fn upsert_message(&mut self, item: TranscriptItem, message_seq: u64) {
        let seq = item.seq;
        // A later reservation may already have reached the tail.
        if seq < self.next_item_seq {
            self.reserve_item(seq);
        }
        self.upsert(item);
        self.link_message(seq, message_seq);
    }

    pub(crate) fn link_message(&mut self, item_seq: u64, message_seq: u64) {
        if self.history_floor == Some(STORE_END) {
            self.history_floor = (message_seq > 0).then_some(message_seq);
        }
        if self.tail.front().is_some_and(|first| item_seq >= first.seq) {
            self.origins.insert(item_seq, message_seq);
        } else {
            // A large streamed cell can already have been evicted before commit.
            self.page_message(message_seq);
        }
    }

    pub(super) fn page_message(&mut self, message_seq: u64) {
        self.history_floor = self.history_floor.max(Some(message_seq.saturating_add(1)));
    }

    // The store replays whole messages. If the cap bisected a message, the
    // retained fragment must not also appear at the front of the live page.
    pub(crate) fn in_memory(&self, item: &TranscriptItem) -> bool {
        self.origins
            .get(&item.seq)
            .is_none_or(|seq| self.history_floor.is_none_or(|floor| *seq >= floor))
    }
}
