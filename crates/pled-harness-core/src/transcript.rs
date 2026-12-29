//! Event sink (seq + broadcast), transcript items and delta coalescing.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pled_harness_types::{
    AgentId, CallId, Event, Message, ToolStatus, TranscriptItem, TranscriptKind,
};
use tokio::sync::broadcast;

/// Per-session event fan-out with a monotonic seq.
///
/// `Clone` shares the seq counter and the channel — a `Session` clones the
/// `Core` daemon-wide sink to publish `Event::SessionStatus` into the same
/// seq space.
#[derive(Clone)]
pub struct EventSink {
    seq: Arc<AtomicU64>,
    tx: broadcast::Sender<(u64, Event)>,
    publish: Arc<Mutex<()>>,
}

pub(crate) const EVENT_SINK_CAPACITY: usize = 256;

impl EventSink {
    /// Capacity [`EVENT_SINK_CAPACITY`]: a lagging client re-syncs with `GetSnapshot`.
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(EVENT_SINK_CAPACITY);
        Self {
            seq: Arc::new(AtomicU64::new(0)),
            tx,
            publish: Arc::new(Mutex::new(())),
        }
    }

    pub fn emit(&self, event: Event) -> u64 {
        let _publish = self
            .publish
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let seq = self.seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let _ = self.tx.send((seq, event));
        seq
    }

    pub fn last_seq(&self) -> u64 {
        self.seq.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<(u64, Event)> {
        self.tx.subscribe()
    }

    /// Live subscribers; `0` means `emit` has nobody to deliver to.
    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

impl Default for EventSink {
    fn default() -> Self {
        Self::new()
    }
}

mod paging;
pub(crate) use paging::STORE_END;

const TAIL_BYTES_CAP: usize = 2 * 1024 * 1024;
const TOOL_ITEMS_CAP: usize = 200;
const TOOL_ITEMS_BYTES_CAP: usize = 1024 * 1024;

fn sum_bytes(values: impl IntoIterator<Item = usize>) -> usize {
    values.into_iter().fold(0usize, usize::saturating_add)
}

fn option_string_bytes(value: &Option<String>) -> usize {
    value.as_ref().map_or(0, String::capacity)
}

fn transcript_item_bytes(item: &TranscriptItem) -> usize {
    let base = sum_bytes([
        std::mem::size_of::<TranscriptItem>(),
        item.agent.as_str().len(),
    ]);
    let kind = match &item.kind {
        pled_harness_types::TranscriptKind::User { text }
        | pled_harness_types::TranscriptKind::Assistant { text, .. }
        | pled_harness_types::TranscriptKind::Reasoning { text, .. } => text.capacity(),
        pled_harness_types::TranscriptKind::ToolCall {
            call_id,
            name,
            title,
            intent,
            preview,
            task,
            ..
        } => sum_bytes([
            call_id.as_str().len(),
            name.capacity(),
            title.capacity(),
            option_string_bytes(intent),
            preview.capacity(),
            task.as_ref().map_or(0, |id| id.as_str().len()),
        ]),
        pled_harness_types::TranscriptKind::Notice { text, .. } => text.capacity(),
        pled_harness_types::TranscriptKind::Images { images } => {
            std::mem::size_of_val(images.as_slice())
        }
        pled_harness_types::TranscriptKind::Files { files } => {
            sum_bytes(files.iter().map(|file| {
                sum_bytes([
                    std::mem::size_of::<pled_harness_types::FileRef>(),
                    file.path.capacity(),
                    file.name.capacity(),
                ])
            }))
        }
        pled_harness_types::TranscriptKind::Permission(request) => sum_bytes([
            request.id.as_str().len(),
            request.agent.as_str().len(),
            request.agent_name.capacity(),
            request.call_id.as_str().len(),
            request.tool.capacity(),
            request.title.capacity(),
            request.detail.capacity(),
        ]),
        pled_harness_types::TranscriptKind::Question { question, answer } => {
            let options = sum_bytes(question.options.iter().map(|option| {
                sum_bytes([
                    std::mem::size_of::<pled_harness_types::QuestionOption>(),
                    option.label.capacity(),
                    option.description.capacity(),
                ])
            }));
            let answer = answer.as_ref().map_or(0, |answer| {
                sum_bytes([
                    answer
                        .selected
                        .capacity()
                        .saturating_mul(std::mem::size_of::<usize>()),
                    answer.free_text.as_ref().map_or(0, String::capacity),
                ])
            });
            sum_bytes([
                question.id.as_str().len(),
                question.agent.as_str().len(),
                question.agent_name.capacity(),
                question.call_id.as_str().len(),
                question.header.capacity(),
                question.question.capacity(),
                question
                    .options
                    .capacity()
                    .saturating_mul(std::mem::size_of::<pled_harness_types::QuestionOption>()),
                options,
                answer,
            ])
        }
        pled_harness_types::TranscriptKind::BashCommand {
            command, output, ..
        } => sum_bytes([command.capacity(), output.capacity()]),
        pled_harness_types::TranscriptKind::AgentMessage {
            subagent,
            subagent_name,
            text,
            reply,
            ..
        } => sum_bytes([
            subagent.as_str().len(),
            subagent_name.capacity(),
            text.capacity(),
            match reply {
                Some(pled_harness_types::AgentReply::Answered { text }) => text.capacity(),
                Some(
                    pled_harness_types::AgentReply::Unanswered
                    | pled_harness_types::AgentReply::Failed
                    | pled_harness_types::AgentReply::Cancelled,
                )
                | None => 0,
            },
        ]),
    };
    sum_bytes([base, kind])
}

fn tool_item_entry_bytes(call_id: &CallId, item: &TranscriptItem) -> usize {
    sum_bytes([
        transcript_item_bytes(item),
        std::mem::size_of::<CallId>().saturating_mul(2),
        call_id.as_str().len().saturating_mul(2),
    ])
}

/// Per-agent transcript bookkeeping: item seqs, the live assistant/reasoning items,
/// tool-call items by call id, and a bounded tail for snapshots.
pub struct TranscriptState {
    pub next_item_seq: u64,
    pub live_assistant: Option<u64>,
    pub live_reasoning: Option<u64>,
    pending_item_seqs: HashSet<u64>,
    pub tool_items: HashMap<CallId, TranscriptItem>,
    tool_item_order: VecDeque<CallId>,
    tool_items_bytes: usize,
    /// Bounded (`session.history_page × 2`) tail of items for snapshots/history.
    pub tail: VecDeque<TranscriptItem>,
    pub tail_cap: usize,
    tail_bytes: usize,
    /// Exclusive store cursor, captured under the same lock as the tail.
    /// None: complete; STORE_END: restored without loading any messages.
    pub(crate) history_floor: Option<u64>,
    /// Only persisted cells still in the bounded tail; notices have no row.
    origins: HashMap<u64, u64>,
}

impl TranscriptState {
    pub fn new(tail_cap: usize) -> Self {
        Self {
            next_item_seq: 0,
            live_assistant: None,
            live_reasoning: None,
            pending_item_seqs: HashSet::new(),
            tool_items: HashMap::new(),
            tool_item_order: VecDeque::new(),
            tool_items_bytes: 0,
            tail: VecDeque::new(),
            tail_cap,
            tail_bytes: 0,
            history_floor: None,
            origins: HashMap::new(),
        }
    }

    /// Forget every item (`/clear`) but keep the counter: a late update for an
    /// item from before the clear then finds no row and is not new, so it
    /// cannot bring that item back.
    pub fn clear(&mut self) {
        *self = Self {
            next_item_seq: self.next_item_seq,
            ..Self::new(self.tail_cap)
        };
    }

    /// Live-only cells (notices, permissions, etc.) occupy the gap before
    /// the next message, never a slot a streaming message can still claim.
    pub fn next_seq(&mut self) -> u64 {
        let mut seq = self.next_item_seq.max(HISTORY_ITEM_BASE);
        if seq & MESSAGE_SLOTS != 0 {
            seq = (seq | (MESSAGE_SLOTS - 1)).saturating_add(1);
        }
        self.reserve_item(seq);
        seq
    }

    /// Seq of the item carrying `question`, when it is still in the tail. A
    /// question answered after the tail rolled over simply has nothing to update.
    pub fn find_question_seq(&self, id: &pled_harness_types::QuestionId) -> Option<u64> {
        self.tail.iter().rev().find_map(|item| match &item.kind {
            TranscriptKind::Question { question, .. } => (&question.id == id).then_some(item.seq),
            TranscriptKind::User { .. }
            | TranscriptKind::Assistant { .. }
            | TranscriptKind::Reasoning { .. }
            | TranscriptKind::ToolCall { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::BashCommand { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::AgentMessage { .. } => None,
        })
    }

    /// Seq of `call`'s row while the call is still running, else `None`.
    ///
    /// Live output arrives from the exec layer addressed to the call that
    /// started the task, so the row is exact even with several calls of a step
    /// in flight. A row that finished keeps its result: output still in transit
    /// when the call ended is dropped, never appended under the final result.
    pub fn running_tool_call_seq(&self, call: &CallId) -> Option<u64> {
        self.tool_item(call).and_then(|item| match &item.kind {
            TranscriptKind::ToolCall { status, .. } => match status {
                ToolStatus::Running => Some(item.seq),
                ToolStatus::Ok
                | ToolStatus::Error
                | ToolStatus::Backgrounded
                | ToolStatus::Denied => None,
            },
            TranscriptKind::User { .. }
            | TranscriptKind::Assistant { .. }
            | TranscriptKind::Reasoning { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::Question { .. }
            | TranscriptKind::BashCommand { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::AgentMessage { .. } => None,
        })
    }

    /// Seq of the item carrying the `Permission` cell for `id`, while it is
    /// still in the tail — the mirror of `find_question_seq`, used when a
    /// pending permission is cancelled without its waiter (interrupt/stop).
    pub fn find_permission_seq(&self, id: &pled_harness_types::PermissionId) -> Option<u64> {
        self.tail.iter().rev().find_map(|item| match &item.kind {
            TranscriptKind::Permission(req) => (&req.id == id).then_some(item.seq),
            TranscriptKind::User { .. }
            | TranscriptKind::Assistant { .. }
            | TranscriptKind::Reasoning { .. }
            | TranscriptKind::ToolCall { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Question { .. }
            | TranscriptKind::BashCommand { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::AgentMessage { .. } => None,
        })
    }

    /// The latest `ToolCall` item for `call_id`, if any — the cell the stream
    /// created at `ToolCallStart` and dispatch updates in place.
    pub fn tool_item(&self, call_id: &CallId) -> Option<&TranscriptItem> {
        self.tool_items.get(call_id)
    }

    /// Resident bytes of the tail. Reported by the runtime stats so a session's
    /// memory cost is observable rather than inferred from a row count.
    pub fn tail_bytes(&self) -> u64 {
        self.tail_bytes as u64
    }

    /// Insert or replace (same seq) in the tail, evicting the oldest past the cap.
    pub fn upsert(&mut self, item: TranscriptItem) {
        let is_new = self.pending_item_seqs.remove(&item.seq) || item.seq >= self.next_item_seq;
        self.next_item_seq = self.next_item_seq.max(item.seq.saturating_add(1));
        let item_bytes = transcript_item_bytes(&item);
        let existing_index = self
            .tail
            .iter()
            .position(|existing| existing.seq == item.seq);
        let tail_accepted = if let Some(index) = existing_index {
            self.tail_bytes = self
                .tail_bytes
                .saturating_sub(transcript_item_bytes(&self.tail[index]));
            self.tail[index] = item.clone();
            self.tail_bytes = self.tail_bytes.saturating_add(item_bytes);
            true
        } else if is_new {
            let index = self
                .tail
                .iter()
                .position(|existing| existing.seq > item.seq)
                .unwrap_or(self.tail.len());
            self.tail.insert(index, item.clone());
            self.tail_bytes = self.tail_bytes.saturating_add(item_bytes);
            true
        } else {
            false
        };
        self.evict_tail();
        self.update_live_items(&item, tail_accepted);
        self.update_tool_item(&item, tail_accepted);
    }

    /// Append a live text or reasoning delta to its unfinished item in the tail,
    /// keeping `tail_bytes` accurate so mid-stream snapshots (attach, session switch,
    /// or broadcast-lag resync) carry everything already emitted.
    pub fn append_delta(&mut self, item_seq: u64, delta: &str, reasoning: bool) {
        if delta.is_empty() {
            return;
        }
        let Some(index) = self
            .tail
            .iter()
            .rposition(|existing| existing.seq == item_seq)
        else {
            return;
        };
        let old_bytes = transcript_item_bytes(&self.tail[index]);
        let target = match (&mut self.tail[index].kind, reasoning) {
            (
                TranscriptKind::Assistant {
                    text,
                    complete: false,
                },
                false,
            )
            | (
                TranscriptKind::Reasoning {
                    text,
                    complete: false,
                },
                true,
            ) => text,
            _ => return,
        };
        target.push_str(delta);
        let new_bytes = transcript_item_bytes(&self.tail[index]);
        self.tail_bytes = self
            .tail_bytes
            .saturating_sub(old_bytes)
            .saturating_add(new_bytes);
        self.evict_tail();
    }

    fn evict_tail(&mut self) {
        while self.tail.len() > self.tail_cap || self.tail_bytes > TAIL_BYTES_CAP {
            self.pop_oldest();
        }
    }

    fn pop_oldest(&mut self) {
        if let Some(item) = self.tail.pop_front() {
            self.tail_bytes = self.tail_bytes.saturating_sub(transcript_item_bytes(&item));
            if let Some(message_seq) = self.origins.remove(&item.seq) {
                self.page_message(message_seq);
            }
        }
    }

    fn update_live_items(&mut self, item: &TranscriptItem, tail_accepted: bool) {
        match &item.kind {
            pled_harness_types::TranscriptKind::Assistant { complete, .. } => {
                if !*complete && tail_accepted {
                    self.live_assistant = Some(item.seq);
                } else if *complete && self.live_assistant == Some(item.seq) {
                    self.live_assistant = None;
                }
            }
            pled_harness_types::TranscriptKind::Reasoning { complete, .. } => {
                if !*complete && tail_accepted {
                    self.live_reasoning = Some(item.seq);
                } else if *complete && self.live_reasoning == Some(item.seq) {
                    self.live_reasoning = None;
                }
            }
            TranscriptKind::User { .. }
            | TranscriptKind::ToolCall { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::Question { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::BashCommand { .. }
            | TranscriptKind::AgentMessage { .. } => {}
        }
    }

    /// Shrink a finished agent's in-memory state: keep the newest `tail_cap`
    /// items within `tail_bytes` (the newest item always stays), and drop every
    /// tool item. Older items stay in the store, which `GetHistory` reads.
    pub(crate) fn retire(&mut self, tail_cap: usize, tail_bytes: usize) {
        while self.tail.len() > tail_cap || (self.tail_bytes > tail_bytes && self.tail.len() > 1) {
            self.pop_oldest();
        }
        self.tail.shrink_to_fit();
        self.origins.shrink_to_fit();
        self.tail_cap = self.tail_cap.min(tail_cap);
        self.tool_items.clear();
        self.tool_items.shrink_to_fit();
        self.tool_item_order.clear();
        self.tool_item_order.shrink_to_fit();
        self.tool_items_bytes = 0;
    }

    /// A retired agent runs again (resume): its tail may grow back to `tail_cap`.
    pub(crate) fn reopen(&mut self, tail_cap: usize) {
        self.tail_cap = self.tail_cap.max(tail_cap);
    }

    fn update_tool_item(&mut self, item: &TranscriptItem, tail_accepted: bool) {
        let pled_harness_types::TranscriptKind::ToolCall { call_id, .. } = &item.kind else {
            return;
        };
        if !tail_accepted
            && self
                .tool_items
                .get(call_id)
                .is_none_or(|existing| existing.seq != item.seq)
        {
            return;
        }
        let previous = self.tool_items.insert(call_id.clone(), item.clone());
        if previous
            .as_ref()
            .is_none_or(|previous| previous.seq != item.seq)
            || !self.tool_item_order.contains(call_id)
        {
            self.tool_item_order.retain(|id| id != call_id);
            let index = self
                .tool_item_order
                .iter()
                .position(|id| {
                    self.tool_items
                        .get(id)
                        .is_some_and(|existing| existing.seq > item.seq)
                })
                .unwrap_or(self.tool_item_order.len());
            self.tool_item_order.insert(index, call_id.clone());
        }
        self.tool_items_bytes = sum_bytes(
            self.tool_items
                .iter()
                .map(|(call_id, item)| tool_item_entry_bytes(call_id, item)),
        );
        self.evict_tool_items();
    }

    fn evict_tool_items(&mut self) {
        while self.tool_items.len() > TOOL_ITEMS_CAP || self.tool_items_bytes > TOOL_ITEMS_BYTES_CAP
        {
            let Some(index) = self.tool_item_order.iter().position(|id| {
                self.tool_items.get(id).is_some_and(|item| {
                    !matches!(
                        &item.kind,
                        pled_harness_types::TranscriptKind::ToolCall {
                            status: pled_harness_types::ToolStatus::Running,
                            ..
                        }
                    )
                })
            }) else {
                break;
            };
            let Some(call_id) = self.tool_item_order.remove(index) else {
                break;
            };
            if let Some(item) = self.tool_items.remove(&call_id) {
                self.tool_items_bytes = self
                    .tool_items_bytes
                    .saturating_sub(tool_item_entry_bytes(&call_id, &item));
            }
        }
    }
}

/// The longest argument a tool title carries (the title is `TITLE_MAX_CHARS` for the
/// protocol); a longer one ends in `…`. Real paths run past the 60 characters this once
/// was, and a title cut there lost the file name with no sign of it.
const TITLE_ARG_MAX_CHARS: usize = 160;

/// `Bash cargo build`, `Edit src/gui/sidebar.rs` — the title is the first
/// *meaningful* string field: preferred keys (`command`, `path`, `pattern`, …)
/// win over field order, so `write {content, path}` still titles by the path.
pub(crate) fn tool_title(name: &str, input: &serde_json::Value, preferred: &[&str]) -> String {
    let with_arg = |key: &str, s: &str| {
        let s = if key == "command" {
            first_line_title(s)
        } else {
            s.trim().to_string()
        };
        let mut arg: String = s.chars().take(TITLE_ARG_MAX_CHARS).collect();
        if s.chars().nth(TITLE_ARG_MAX_CHARS).is_some() {
            arg.push('…');
        }
        format!("{name} {arg}")
    };
    if let Some(obj) = input.as_object() {
        for key in preferred {
            if let Some(s) = obj.get(*key).and_then(serde_json::Value::as_str)
                && !s.trim().is_empty()
            {
                return with_arg(key, s);
            }
        }
        for (k, v) in obj {
            if k != "intent"
                && k != "accept_large_output"
                && let Some(s) = v.as_str()
                && !s.trim().is_empty()
            {
                return with_arg(k, s);
            }
        }
    }
    name.to_string()
}

/// A multi-line command titles by its first non-blank line, ` …` marking the
/// rest: a newline in a title leaks into `agent.activity` and the tool phase.
fn first_line_title(command: &str) -> String {
    let mut lines = command
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    if lines.next().is_some() {
        format!("{first} …")
    } else {
        first.to_string()
    }
}

/// Each message has 2^16 live-only slots before its 2^16 projected cells.
/// Even the last of 2^32 messages fits exactly in a JSON client's f64.
pub const HISTORY_ITEM_BASE: u64 = 1 << 48;
const MESSAGE_SLOTS: u64 = 1 << 16;

/// A durable cell keeps this identity through streaming, eviction and resume.
pub fn store_item_seq(message_seq: u64, index: usize) -> u64 {
    let message = message_seq.min(u64::from(u32::MAX));
    let index = (index as u64).min(MESSAGE_SLOTS - 1);
    HISTORY_ITEM_BASE + message * (2 * MESSAGE_SLOTS) + MESSAGE_SLOTS + index
}

/// Last message at or before this position, including gaps for live-only cells.
pub fn store_item_message_seq(item_seq: u64) -> Option<u64> {
    item_seq
        .checked_sub(HISTORY_ITEM_BASE + MESSAGE_SLOTS)
        .map(|offset| offset / (2 * MESSAGE_SLOTS))
}

/// One projected transcript item together with the persisted message it came
/// from.
///
/// Only visible blocks consume sub-indices. A result updates its call in
/// place, so it cannot change the call's identity.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryItem {
    /// `seq` of the message row this item was projected from. For a `ToolCall`
    /// that is the `tool_use` message, even when a later `tool_result` message
    /// is what completed it.
    pub message_seq: u64,
    pub item: TranscriptItem,
}

/// Convert persisted history into transcript items (used for resume and
/// `GetHistory` beyond the in-memory tail). Hidden messages are skipped; tool_use and
/// tool_result pairs become one `ToolCall` item with the final status.
pub fn history_to_items(agent: &AgentId, messages: &[(u64, Arc<Message>)]) -> Vec<HistoryItem> {
    use pled_harness_types::{ContentBlock, MessageKind, Role, ToolStatus, TranscriptKind};

    let mut items: Vec<HistoryItem> = Vec::new();
    let mut tool_indices: HashMap<CallId, usize> = HashMap::new();

    for (msg_seq, msg) in messages {
        if msg.meta.hidden
            || matches!(
                msg.meta.kind,
                MessageKind::Injected | MessageKind::SystemReminder
            )
        {
            continue;
        }
        let start = items.len();
        let push = |items: &mut Vec<HistoryItem>, kind| {
            items.push(HistoryItem {
                message_seq: *msg_seq,
                item: TranscriptItem {
                    seq: store_item_seq(*msg_seq, items.len() - start),
                    agent: agent.clone(),
                    ts_ms: msg.meta.timestamp_ms,
                    kind,
                },
            });
        };

        match msg.role {
            Role::User => {
                // The reference lines of attached files close the text the model reads;
                // they come back as a `Files` row of chips instead.
                let mut text =
                    pled_harness_types::strip_reference_block(&msg.text(), &msg.meta.files)
                        .to_owned();
                // Attached images get a placeholder line so a reloaded session
                // still shows what the prompt carried; stored images get their
                // own `Images` row right below instead.
                for block in &msg.content {
                    if let ContentBlock::Image { source } = block
                        && source.image_ref().is_none()
                    {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(&source.placeholder());
                    }
                }
                push(&mut items, TranscriptKind::User { text });
                let images = msg.image_refs();
                if !images.is_empty() {
                    push(&mut items, TranscriptKind::Images { images });
                }
                if !msg.meta.files.is_empty() {
                    push(
                        &mut items,
                        TranscriptKind::Files {
                            files: msg.meta.files.clone(),
                        },
                    );
                }
            }
            Role::Assistant => {
                for block in &msg.content {
                    match block {
                        ContentBlock::Reasoning { text, .. } => {
                            if !text.is_empty() {
                                push(
                                    &mut items,
                                    TranscriptKind::Reasoning {
                                        text: text.clone(),
                                        complete: true,
                                    },
                                );
                            }
                        }
                        ContentBlock::Text { text } => {
                            if !text.is_empty() {
                                push(
                                    &mut items,
                                    TranscriptKind::Assistant {
                                        text: text.clone(),
                                        complete: true,
                                    },
                                );
                            }
                        }
                        ContentBlock::ToolUse { id, name, input } => {
                            let (name, input) = crate::compaction::history_call(name, input);
                            let title = tool_title(name, &input, crate::turn::tools::TITLE_KEYS);
                            let intent = pled_harness_tools::intent_of(&input);
                            let item_idx = items.len();
                            push(
                                &mut items,
                                TranscriptKind::ToolCall {
                                    call_id: id.clone(),
                                    name: name.to_owned(),
                                    title,
                                    intent,
                                    status: ToolStatus::Running,
                                    preview: String::new(),
                                    diff: None,
                                    duration_ms: None,
                                    task: None,
                                },
                            );
                            tool_indices.insert(id.clone(), item_idx);
                        }
                        ContentBlock::ToolResult { .. } | ContentBlock::Image { .. } => {}
                    }
                }
            }
            Role::Tool => {
                for block in &msg.content {
                    if let ContentBlock::ToolResult {
                        call_id,
                        content,
                        is_error,
                    } = block
                        && let Some(&idx) = tool_indices.get(call_id)
                        && let TranscriptKind::ToolCall {
                            ref mut status,
                            ref mut preview,
                            ..
                        } = items[idx].item.kind
                    {
                        *status = if *is_error {
                            ToolStatus::Error
                        } else {
                            ToolStatus::Ok
                        };
                        *preview = pled_harness_types::truncate_head_tail(
                            content,
                            pled_harness_types::PREVIEW_CAP_CHARS,
                        );
                    }
                }
                // Images a tool returned render right below its call row.
                let images = msg.image_refs();
                if !images.is_empty() {
                    push(&mut items, TranscriptKind::Images { images });
                }
            }
            Role::System => {}
        }
    }

    items
}

/// Coalesces text deltas: flush when ≥ `max_bytes` or `max_age` since the first
/// buffered byte. The turn loop calls `push` on each delta and `take_if_due`/`take`
/// around its stream polling, arming a timer for `deadline()` only while data is buffered.
pub struct DeltaCoalescer {
    buf: String,
    since: Option<Instant>,
    pub max_bytes: usize,
    pub max_age: Duration,
}

impl DeltaCoalescer {
    pub fn new() -> Self {
        Self {
            buf: String::new(),
            since: None,
            max_bytes: 256,
            max_age: Duration::from_millis(25),
        }
    }

    pub fn push(&mut self, text: &str, now: Instant) -> Option<String> {
        if self.buf.is_empty() && !text.is_empty() && text.len() >= self.max_bytes {
            self.since = None;
            return Some(text.to_owned());
        }
        if self.since.is_none() {
            self.since = Some(now);
        }
        self.buf.push_str(text);
        if self.buf.len() >= self.max_bytes {
            return self.take();
        }
        None
    }

    /// When the buffered data becomes due; `None` while nothing is buffered.
    pub fn deadline(&self) -> Option<Instant> {
        self.since.map(|since| since + self.max_age)
    }

    pub fn take_if_due(&mut self, now: Instant) -> Option<String> {
        match self.since {
            Some(since) if now.duration_since(since) >= self.max_age => self.take(),
            Some(_) | None => None,
        }
    }

    pub fn take(&mut self) -> Option<String> {
        self.since = None;
        if self.buf.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.buf))
        }
    }
}

impl Default for DeltaCoalescer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "transcript_tests.rs"]
mod tests;
