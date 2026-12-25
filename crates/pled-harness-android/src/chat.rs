//! What the chat screen shows of one attached session, folded from the daemon's snapshots and
//! events: the main agent's transcript, the prompts waiting for an answer, the turn state.
//!
//! Pure data, no UI types. The list the screen draws is `len()` rows; `signature()` tells the
//! list which of them changed (see `list_patch`).

use pled_harness_types::{
    Event, ModelInfo, PermissionId, PermissionRequest, Question, QuestionId, SessionMeta,
    SessionSnapshot, ToolStatus, TranscriptItem, TranscriptKind, TurnStop,
};

use crate::format::keep_tail;

#[cfg(test)]
#[path = "chat_tests.rs"]
mod chat_tests;

/// Initial transcript items kept. Loading older history raises the per-model cap up to
/// [`MAX_HISTORY_CAP`] so paged items stay visible.
pub const MAX_ITEMS: usize = 400;
/// Maximum transcript items retained after paging older history.
pub const MAX_HISTORY_CAP: usize = 5_000;
/// Number of items requested per `GetHistory` page.
pub const HISTORY_PAGE_SIZE: u32 = 100;
/// Characters of a running tool's live output kept (the tail is what shows).
const TOOL_OUTPUT_TAIL: usize = 4_000;

/// What identifies a row across updates.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    Item(u64),
    Permission(PermissionId),
    Question(QuestionId),
    Working,
    Failure,
}

/// One row of the chat list.
#[derive(Debug)]
pub enum Row<'a> {
    Item(&'a TranscriptItem),
    Permission {
        request: &'a PermissionRequest,
        /// The answer is on its way; the daemon has not confirmed it yet.
        answering: bool,
    },
    Question {
        question: &'a Question,
        /// Options ticked so far on a multi-select question, in tick order.
        picked: &'a [usize],
        /// The answer is on its way; the daemon has not confirmed it yet.
        answering: bool,
    },
    /// A turn runs and nothing else shows it.
    Working,
    Failure(&'a str),
}

struct Slot {
    item: TranscriptItem,
    rev: u64,
}

struct PendingPermission {
    request: PermissionRequest,
    answering: bool,
}

struct PendingQuestion {
    question: Question,
    picked: Vec<usize>,
    answering: bool,
}

impl PendingQuestion {
    fn new(question: Question) -> Self {
        Self {
            question,
            picked: Vec::new(),
            answering: false,
        }
    }
}

pub struct ChatModel {
    meta: SessionMeta,
    last_seq: u64,
    slots: Vec<Slot>,
    item_cap: usize,
    has_more_history: bool,
    loading_history: bool,
    permissions: Vec<PendingPermission>,
    questions: Vec<PendingQuestion>,
    turn_active: bool,
    failure: Option<String>,
    models: Vec<ModelInfo>,
    /// Counts every change of a row, so equal `(key, rev)` means an unchanged row. Never
    /// restarts: a snapshot reloads the rows under new revisions.
    next_rev: u64,
}

/// Whether the transcript shows the item. Reasoning stays out of a phone's way; a prompt that
/// is still open is a card (`permissions`, `questions`), and its answer lands as a notice.
/// Images and attached files render as compact metadata badges so attachments are never invisible.
fn shown(kind: &TranscriptKind) -> bool {
    match kind {
        TranscriptKind::User { .. }
        | TranscriptKind::Assistant { .. }
        | TranscriptKind::ToolCall { .. }
        | TranscriptKind::Notice { .. }
        | TranscriptKind::BashCommand { .. }
        | TranscriptKind::AgentMessage { .. }
        | TranscriptKind::Images { .. }
        | TranscriptKind::Files { .. } => true,
        TranscriptKind::Question { answer, .. } => answer.is_some(),
        TranscriptKind::Reasoning { .. } | TranscriptKind::Permission(_) => false,
    }
}

impl ChatModel {
    pub fn new(snapshot: SessionSnapshot) -> Self {
        let mut model = Self {
            meta: snapshot.meta.clone(),
            last_seq: snapshot.seq,
            slots: Vec::new(),
            item_cap: MAX_ITEMS,
            has_more_history: false,
            loading_history: false,
            permissions: Vec::new(),
            questions: Vec::new(),
            turn_active: false,
            failure: None,
            models: Vec::new(),
            next_rev: 1,
        };
        model.load(snapshot);
        model
    }

    /// Replaces everything with what the snapshot says (a reconnect, a resync).
    pub fn load(&mut self, snapshot: SessionSnapshot) {
        self.last_seq = snapshot.seq;
        self.meta = snapshot.meta;
        self.has_more_history = snapshot.has_more_history;
        self.loading_history = false;
        self.slots.clear();
        let incoming_truncated = snapshot.transcript.len() > self.item_cap;
        for item in snapshot.transcript {
            self.upsert(item);
        }
        if incoming_truncated {
            self.has_more_history = true;
        }
        self.permissions = snapshot
            .pending_permissions
            .into_iter()
            .map(|request| PendingPermission {
                request,
                answering: false,
            })
            .collect();
        self.questions = snapshot
            .pending_questions
            .into_iter()
            .map(PendingQuestion::new)
            .collect();
        self.turn_active = snapshot.turn_active;
        self.failure = snapshot.terminal_error.filter(|_| !snapshot.turn_active);
        self.next_rev += 1;
    }

    pub fn meta(&self) -> &SessionMeta {
        &self.meta
    }

    pub fn turn_active(&self) -> bool {
        self.turn_active
    }

    pub fn has_more_history(&self) -> bool {
        self.has_more_history
    }

    pub fn loading_history(&self) -> bool {
        self.loading_history
    }

    pub fn set_loading_history(&mut self, loading: bool) {
        self.loading_history = loading;
    }

    pub fn oldest_seq(&self) -> Option<u64> {
        self.slots.first().map(|slot| slot.item.seq)
    }

    pub fn models(&self) -> &[ModelInfo] {
        &self.models
    }

    /// Prepends an older history page fetched via `Request::GetHistory`, raising the retention
    /// cap (bounded by [`MAX_HISTORY_CAP`]) so older rows remain visible past [`MAX_ITEMS`].
    pub fn prepend_history(&mut self, items: Vec<TranscriptItem>, has_more: bool) -> usize {
        self.loading_history = false;
        self.has_more_history = has_more;
        let mut added = 0;
        for item in items {
            if !item.agent.is_main() || !shown(&item.kind) {
                continue;
            }
            if let Err(ix) = self
                .slots
                .binary_search_by_key(&item.seq, |slot| slot.item.seq)
            {
                let rev = self.next_rev;
                self.next_rev += 1;
                self.slots.insert(ix, Slot { item, rev });
                added += 1;
            }
        }
        if added > 0 {
            self.item_cap = self.item_cap.max(self.slots.len()).min(MAX_HISTORY_CAP);
            if self.slots.len() > self.item_cap {
                self.slots.drain(..self.slots.len() - self.item_cap);
            }
        }
        added
    }

    /// A prompt waits for the user: the turn is blocked on it.
    pub fn needs_answer(&self) -> bool {
        !self.permissions.is_empty() || !self.questions.is_empty()
    }

    fn working(&self) -> bool {
        self.turn_active && !self.needs_answer()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
            + self.permissions.len()
            + self.questions.len()
            + usize::from(self.working())
            + usize::from(self.failure.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn row(&self, ix: usize) -> Option<Row<'_>> {
        let mut ix = ix;
        if let Some(slot) = self.slots.get(ix) {
            return Some(Row::Item(&slot.item));
        }
        ix -= self.slots.len();
        if let Some(pending) = self.permissions.get(ix) {
            return Some(Row::Permission {
                request: &pending.request,
                answering: pending.answering,
            });
        }
        ix -= self.permissions.len();
        if let Some(pending) = self.questions.get(ix) {
            return Some(Row::Question {
                question: &pending.question,
                picked: &pending.picked,
                answering: pending.answering,
            });
        }
        ix -= self.questions.len();
        if self.working() {
            if ix == 0 {
                return Some(Row::Working);
            }
            ix -= 1;
        }
        match (&self.failure, ix) {
            (Some(text), 0) => Some(Row::Failure(text)),
            _ => None,
        }
    }

    /// `(key, revision)` of every row, in order.
    pub fn signature(&self) -> Vec<(RowKey, u64)> {
        let items = self
            .slots
            .iter()
            .map(|slot| (RowKey::Item(slot.item.seq), slot.rev));
        let permissions = self.permissions.iter().map(|pending| {
            (
                RowKey::Permission(pending.request.id.clone()),
                u64::from(pending.answering),
            )
        });
        let questions = self.questions.iter().map(|pending| {
            (
                RowKey::Question(pending.question.id.clone()),
                u64::from(pending.answering),
            )
        });
        let working = self.working().then_some((RowKey::Working, 0));
        let failure = self
            .failure
            .as_ref()
            .map(|text| (RowKey::Failure, text.len() as u64));
        items
            .chain(permissions)
            .chain(questions)
            .chain(working)
            .chain(failure)
            .collect()
    }

    /// The user tapped Allow/Deny: show the card as answered until the daemon confirms.
    pub fn set_answering(&mut self, permission: &PermissionId, answering: bool) {
        if let Some(pending) = self
            .permissions
            .iter_mut()
            .find(|pending| &pending.request.id == permission)
        {
            pending.answering = answering;
        }
    }

    fn question_mut(&mut self, question: &QuestionId) -> Option<&mut PendingQuestion> {
        self.questions
            .iter_mut()
            .find(|pending| &pending.question.id == question)
    }

    /// Whether the question still waits for an answer.
    pub fn is_asking(&self, question: &QuestionId) -> bool {
        self.questions
            .iter()
            .any(|pending| &pending.question.id == question)
    }

    /// The user tapped an option of a multi-select question: tick it, or untick it.
    pub fn toggle_pick(&mut self, question: &QuestionId, option: usize) {
        if let Some(pending) = self.question_mut(question)
            && option < pending.question.options.len()
            && !pending.answering
        {
            match pending.picked.iter().position(|&picked| picked == option) {
                Some(at) => {
                    pending.picked.remove(at);
                }
                None => pending.picked.push(option),
            }
        }
    }

    /// What a multi-select question has ticked so far.
    pub fn picks(&self, question: &QuestionId) -> &[usize] {
        self.questions
            .iter()
            .find(|pending| &pending.question.id == question)
            .map_or(&[], |pending| &pending.picked)
    }

    /// The answer to a question is on its way (or it was refused and the card is live again).
    pub fn set_question_answering(&mut self, question: &QuestionId, answering: bool) {
        if let Some(pending) = self.question_mut(question) {
            pending.answering = answering;
        }
    }

    /// A failure to show as the last row (a request the daemon refused).
    pub fn fail(&mut self, message: String) {
        self.failure = Some(message);
    }

    /// A snapshot reply races the event pump. Retry stale replies instead of rolling back
    /// a prompt or a turn final; the snapshot covers all session events through its seq.
    pub fn refresh(&mut self, snapshot: SessionSnapshot) -> bool {
        if snapshot.seq < self.last_seq {
            return true;
        }
        self.load(snapshot);
        false
    }

    pub fn apply_at(&mut self, seq: u64, event: Event) {
        if matches!(event, Event::ModelsUpdated { .. }) {
            self.apply(event);
            return;
        }
        if seq > self.last_seq && !event.is_global() {
            self.last_seq = seq;
            self.apply(event);
        }
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::SessionUpdated(meta) => self.meta = meta,
            Event::ModelsUpdated { models } => self.models = models,
            Event::ItemAdded(item) | Event::ItemUpdated(item) => self.upsert(item),
            Event::TextDelta {
                agent,
                item_seq,
                text,
            } if agent.is_main() => {
                if let Some(slot) = self.slot_mut(item_seq)
                    && let TranscriptKind::Assistant { text: shown, .. } = &mut slot.item.kind
                {
                    shown.push_str(&text);
                    self.touch(item_seq);
                }
            }
            Event::ToolOutput {
                agent,
                item_seq,
                text,
            } if agent.is_main() => {
                if let Some(slot) = self.slot_mut(item_seq)
                    && let TranscriptKind::ToolCall {
                        status: ToolStatus::Running,
                        preview,
                        ..
                    } = &mut slot.item.kind
                {
                    preview.push_str(&text);
                    keep_tail(preview, TOOL_OUTPUT_TAIL);
                    self.touch(item_seq);
                }
            }
            Event::TurnStarted { agent, .. } if agent.is_main() => {
                self.turn_active = true;
                self.failure = None;
            }
            Event::TurnEnded { agent, stop, .. } if agent.is_main() => {
                self.turn_active = false;
                if let TurnStop::Failed { message } = stop {
                    self.failure = Some(message);
                }
            }
            Event::PermissionRequested(request) => {
                if !self
                    .permissions
                    .iter()
                    .any(|pending| pending.request.id == request.id)
                {
                    self.permissions.push(PendingPermission {
                        request,
                        answering: false,
                    });
                }
            }
            Event::PermissionResolved { permission, .. } => {
                self.permissions
                    .retain(|pending| pending.request.id != permission);
            }
            Event::QuestionAsked(question) => {
                if !self.is_asking(&question.id) {
                    self.questions.push(PendingQuestion::new(question));
                }
            }
            Event::QuestionResolved { question, .. } => {
                self.questions
                    .retain(|pending| pending.question.id != question);
            }
            Event::ContextCleared => {
                self.slots.clear();
                self.has_more_history = false;
                self.loading_history = false;
                self.item_cap = MAX_ITEMS;
                self.permissions.clear();
                self.questions.clear();
                self.failure = None;
            }
            // Session-wide chatter the phone does not show: plans, agents, tasks, usage,
            // toasts, auth, network, remote state, other agents' deltas.
            Event::TextDelta { .. }
            | Event::ToolOutput { .. }
            | Event::TurnStarted { .. }
            | Event::TurnEnded { .. }
            | Event::ReasoningDelta { .. }
            | Event::PermissionExplained { .. }
            | Event::PlanUpdated(_)
            | Event::AgentAdded(_)
            | Event::AgentUpdated(_)
            | Event::TaskAdded(_)
            | Event::TaskUpdated(_)
            | Event::UsageUpdated(_)
            | Event::Toast { .. }
            | Event::DaemonShuttingDown
            | Event::PluginToast { .. }
            | Event::PluginStatus { .. }
            | Event::CronUpdated(_)
            | Event::CronRemoved(_)
            | Event::MonitorUpdated(_)
            | Event::LoginProgress { .. }
            | Event::AuthUpdated(_)
            | Event::Resync { .. }
            | Event::SessionStatus { .. }
            | Event::ProviderWait { .. }
            | Event::TransportRateLimit { .. }
            | Event::RequestThroughput { .. }
            | Event::TransportEvicted { .. }
            | Event::NetworkStatus(_)
            | Event::RemoteStatus(_)
            | Event::UpdateStatus(_)
            | Event::VoiceTranscript { .. }
            | Event::VoiceError { .. } => {}
        }
    }

    fn slot_mut(&mut self, seq: u64) -> Option<&mut Slot> {
        let ix = self
            .slots
            .binary_search_by_key(&seq, |slot| slot.item.seq)
            .ok()?;
        self.slots.get_mut(ix)
    }

    fn touch(&mut self, seq: u64) {
        let rev = self.next_rev;
        if let Some(slot) = self.slot_mut(seq) {
            slot.rev = rev;
            self.next_rev += 1;
        }
    }

    /// Inserts or replaces the main agent's item with this `seq`; an item the chat does not show
    /// removes what the seq held.
    fn upsert(&mut self, item: TranscriptItem) {
        if !item.agent.is_main() {
            return;
        }
        let found = self
            .slots
            .binary_search_by_key(&item.seq, |slot| slot.item.seq);
        if !shown(&item.kind) {
            if let Ok(ix) = found {
                self.slots.remove(ix);
            }
            return;
        }
        let slot = Slot {
            item,
            rev: self.next_rev,
        };
        self.next_rev += 1;
        match found {
            Ok(ix) => self.slots[ix] = slot,
            Err(ix) => self.slots.insert(ix, slot),
        }
        if self.slots.len() > self.item_cap {
            self.slots.drain(..self.slots.len() - self.item_cap);
            self.has_more_history = true;
        }
    }
}
