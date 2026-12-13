//! Model-visible history and ordered user-message reservations.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

use pled_harness_types::Message;

use super::Agent;

pub(crate) struct MessageReservation {
    seq: u64,
    message: Arc<Message>,
    persisted: std::sync::atomic::AtomicBool,
    finalized: std::sync::atomic::AtomicBool,
    admission: Mutex<Option<String>>,
}

impl MessageReservation {
    pub(crate) fn seq(&self) -> u64 {
        self.seq
    }

    pub(crate) fn message(&self) -> &Arc<Message> {
        &self.message
    }

    pub(crate) fn persist(&self) {
        self.persisted
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn set_admission(&self, admission: String) {
        *self
            .admission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(admission);
    }

    pub(crate) fn admission(&self) -> Option<String> {
        self.admission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn is_persisted(&self) -> bool {
        self.persisted.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn discard(&self) {
        self.finalized
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The model-visible history of one agent: a compaction summary (if any) plus the
/// messages after it. Messages are `Arc` so a forked subagent shares them.
#[derive(Clone, Default)]
pub struct History {
    pub messages: Vec<Arc<Message>>,
    pub(crate) message_seqs: Vec<u64>,
    pub(crate) free_seqs: BTreeSet<u64>,
    /// Seq of the next message (per session+agent, persisted with the message).
    pub next_seq: u64,
    pub summary: Option<String>,
    /// Seq up to which the summary replaces history.
    pub summary_upto: u64,
    /// Estimated tokens of `messages` (kept incrementally; refreshed by real usage).
    pub estimated_tokens: u32,
    /// `messages[..wire_len]` are what the provider has seen (and caches); see `wire`.
    pub(crate) wire_len: usize,
    /// Seqs of already-sent messages the user withdrew: kept in place, answered by a
    /// marker at the end of the history instead (see `wire`).
    pub(crate) withdrawn: BTreeSet<u64>,
    /// Compaction and context cuts can replace stored originals with in-memory stubs.
    pub(crate) rewritten: bool,
    pub(crate) attribution: crate::analyze::attribution::HistoryPrefix,
}

impl History {
    /// Append and return the assigned seq.
    pub fn push(&mut self, msg: Message) -> (u64, Arc<Message>) {
        let reservation = self.reserve(msg);
        let seq = reservation.seq();
        let message = reservation.message().clone();
        self.commit_reserved(&reservation);
        (seq, message)
    }

    pub(crate) fn reserve_seq(&mut self) -> u64 {
        self.free_seqs.pop_first().unwrap_or_else(|| {
            let seq = self.next_seq;
            self.next_seq = self.next_seq.saturating_add(1);
            seq
        })
    }

    pub(crate) fn reserve(&mut self, msg: Message) -> Arc<MessageReservation> {
        Self::reserved_message(self.reserve_seq(), msg)
    }

    pub(crate) fn reserved_message(seq: u64, msg: Message) -> Arc<MessageReservation> {
        Arc::new(MessageReservation {
            seq,
            message: Arc::new(msg),
            persisted: std::sync::atomic::AtomicBool::new(false),
            finalized: std::sync::atomic::AtomicBool::new(false),
            admission: Mutex::new(None),
        })
    }

    pub(crate) fn commit_reserved(&mut self, reservation: &MessageReservation) {
        if reservation
            .finalized
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        let seq = reservation.seq;
        if self.message_seqs.last().is_none_or(|last| *last < seq) {
            self.estimated_tokens = self
                .estimated_tokens
                .saturating_add(reservation.message.estimate_tokens());
            self.message_seqs.push(seq);
            self.messages.push(reservation.message.clone());
            return;
        }
        self.attribution = Default::default();
        let index = match self.message_seqs.binary_search(&seq) {
            Ok(index) => {
                let previous_tokens = self.messages[index].estimate_tokens();
                self.messages[index] = reservation.message.clone();
                self.rewritten = true;
                self.estimated_tokens = self
                    .estimated_tokens
                    .saturating_sub(previous_tokens)
                    .saturating_add(reservation.message.estimate_tokens());
                return;
            }
            Err(index) => index,
        };
        self.estimated_tokens = self
            .estimated_tokens
            .saturating_add(reservation.message.estimate_tokens());
        self.message_seqs.insert(index, seq);
        self.messages.insert(index, reservation.message.clone());
        if index < self.wire_len {
            // A reservation older than the last request committed after it (its store
            // write straddled the request): the seq order puts it inside the prefix
            // the provider already holds. Rare (milliseconds wide) and it costs one
            // cache miss; the watermark still counts everything that was sent.
            log::warn!("message seq {seq} committed inside the sent prefix (index {index})");
            self.wire_len += 1;
        }
    }

    pub(crate) fn rollback_reserved(&mut self, reservation: &MessageReservation) {
        if reservation
            .finalized
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        if reservation.is_persisted() {
            return;
        }
        let seq = reservation.seq;
        if self.message_seqs.binary_search(&seq).is_ok() {
            return;
        }
        self.free_seqs.insert(seq);
        while self.free_seqs.contains(&self.next_seq.saturating_sub(1)) && self.next_seq > 0 {
            self.free_seqs.remove(&self.next_seq.saturating_sub(1));
            self.next_seq -= 1;
        }
    }

    pub(crate) fn restore_row(&mut self, seq: u64, message: Arc<Message>) {
        self.free_seqs.remove(&seq);
        self.next_seq = self.next_seq.max(seq.saturating_add(1));
        if self.message_seqs.last().is_none_or(|last| *last < seq) {
            self.message_seqs.push(seq);
            self.messages.push(message.clone());
            self.estimated_tokens = self
                .estimated_tokens
                .saturating_add(message.estimate_tokens());
            return;
        }
        let index = match self.message_seqs.binary_search(&seq) {
            Ok(_) => return,
            Err(index) => index,
        };
        self.attribution = Default::default();
        self.message_seqs.insert(index, seq);
        self.messages.insert(index, message.clone());
        self.estimated_tokens = self
            .estimated_tokens
            .saturating_add(message.estimate_tokens());
    }

    #[cfg(test)]
    pub(crate) fn restore_rows(&mut self, mut rows: Vec<(u64, Arc<Message>)>) {
        if rows.is_empty() {
            return;
        }
        rows.sort_unstable_by_key(|(seq, _)| *seq);
        rows.dedup_by(|left, right| left.0 == right.0);
        for (seq, _) in &rows {
            self.free_seqs.remove(seq);
            self.next_seq = self.next_seq.max(seq.saturating_add(1));
        }

        if self
            .message_seqs
            .last()
            .is_none_or(|last| rows[0].0 > *last)
        {
            self.message_seqs.reserve(rows.len());
            self.messages.reserve(rows.len());
            for (seq, message) in rows {
                self.message_seqs.push(seq);
                self.messages.push(message);
            }
            self.recompute_token_estimate();
            return;
        }

        self.attribution = Default::default();
        let old_seqs = std::mem::take(&mut self.message_seqs);
        let old_messages = std::mem::take(&mut self.messages);
        let total = old_seqs.len().saturating_add(rows.len());
        let mut merged_seqs = Vec::with_capacity(total);
        let mut merged_messages = Vec::with_capacity(total);
        let old = old_seqs.into_iter().zip(old_messages);
        let mut restored = rows.into_iter().peekable();
        for (old_seq, old_message) in old {
            if let Some(&(restored_seq, _)) = restored.peek() {
                if old_seq < restored_seq {
                    merged_seqs.push(old_seq);
                    merged_messages.push(old_message);
                    continue;
                }
                if old_seq > restored_seq {
                    if let Some((seq, message)) = restored.next() {
                        merged_seqs.push(seq);
                        merged_messages.push(message);
                    }
                    continue;
                }
                drop(restored.next());
            }
            merged_seqs.push(old_seq);
            merged_messages.push(old_message);
        }
        for (seq, message) in restored {
            merged_seqs.push(seq);
            merged_messages.push(message);
        }
        self.message_seqs = merged_seqs;
        self.messages = merged_messages;
        self.recompute_token_estimate();
    }

    #[cfg(test)]
    fn recompute_token_estimate(&mut self) {
        self.estimated_tokens = self
            .summary
            .as_deref()
            .map(pled_harness_types::estimate_tokens)
            .unwrap_or(0)
            .saturating_add(
                self.messages
                    .iter()
                    .map(|message| message.estimate_tokens())
                    .sum::<u32>(),
            );
    }

    pub(crate) fn clear(&mut self) {
        self.messages = Vec::new();
        self.message_seqs = Vec::new();
        self.free_seqs = BTreeSet::new();
        self.summary = None;
        self.summary_upto = 0;
        self.estimated_tokens = 0;
        self.wire_len = 0;
        self.withdrawn.clear();
        self.rewritten = false;
        self.attribution = Default::default();
    }

    pub fn rows(&self) -> Vec<(u64, Arc<Message>)> {
        self.message_seqs
            .iter()
            .copied()
            .zip(self.messages.iter().cloned())
            .collect()
    }
}

impl Agent {
    pub(crate) fn reserve_user_message(&self, msg: Message) -> Arc<MessageReservation> {
        let mut pending = self
            .pending_user_messages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut history = self
            .history
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let reservation = history.reserve(msg);
        pending.push_back(reservation.clone());
        reservation
    }

    pub(crate) fn reserve_user_message_with_admission(
        &self,
        msg: Message,
        admission: String,
    ) -> Arc<MessageReservation> {
        let reservation = self.reserve_user_message(msg);
        reservation.set_admission(admission);
        reservation
    }

    pub(crate) fn rollback_user_message(&self, reservation: &Arc<MessageReservation>) {
        let mut pending = self
            .pending_user_messages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(index) = pending
            .iter()
            .position(|candidate| Arc::ptr_eq(candidate, reservation))
        {
            pending.remove(index);
        }
        self.history
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .rollback_reserved(reservation);
    }

    pub(crate) fn commit_pending_user_messages(&self) -> bool {
        let mut pending = self
            .pending_user_messages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ready = pending
            .iter()
            .take_while(|reservation| reservation.is_persisted())
            .cloned()
            .collect::<Vec<_>>();
        if ready.is_empty() {
            return false;
        }
        pending.drain(..ready.len());
        let mut history = self
            .history
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for reservation in &ready {
            history.commit_reserved(reservation);
        }
        true
    }

    pub(crate) fn discard_pending_user_messages(&self) -> Vec<String> {
        let mut pending_user_messages = self
            .pending_user_messages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut discarded_message_seqs = self
            .discarded_message_seqs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let pending = pending_user_messages.drain(..).collect::<Vec<_>>();
        for reservation in &pending {
            reservation.discard();
            discarded_message_seqs.extend([reservation.seq()]);
        }
        pending
            .iter()
            .filter_map(|reservation| reservation.admission())
            .collect()
    }

    pub(crate) fn discarded_message_seqs(&self) -> HashSet<u64> {
        self.discarded_message_seqs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
    #[cfg(test)]
    pub(crate) fn has_pending_user_messages(&self) -> bool {
        !self
            .pending_user_messages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_empty()
    }

    pub(crate) fn persisted_pending_user_messages(&self) -> Vec<(u64, Arc<Message>)> {
        self.pending_user_messages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|reservation| reservation.is_persisted())
            .map(|reservation| (reservation.seq(), reservation.message().clone()))
            .collect()
    }
}
