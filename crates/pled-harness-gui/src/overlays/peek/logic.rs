//! Pure view-model conversion, transcript grouping, and change detection for [`super::AgentPeek`].

use pled_harness_i18n::t;
use pled_harness_types::{
    AgentInfo, AgentStatus, ToastLevel, TranscriptItem, TranscriptKind, truncate_chars,
};

use crate::transcript::tools::{
    GroupedTranscriptEntry, ToolCallRow, ToolGroup, group_consecutive_calls,
};

/// Default maximum number of grouped transcript entries displayed inside [`super::AgentPeek`].
pub const DEFAULT_PEEK_ROWS: usize = 12;

/// Maximum characters kept for a single plain-text message inside the peek body.
const PEEK_MESSAGE_MAX_CHARS: usize = 600;

/// Caller-supplied state rendered by [`super::AgentPeek`].
#[derive(Clone, Debug, PartialEq)]
pub struct AgentPeekData {
    pub info: AgentInfo,
    pub task: String,
    pub cost_usd: Option<f64>,
    pub elapsed_ms: u64,
    pub transcript: Vec<TranscriptItem>,
    pub max_rows: usize,
    /// The main session's turn is live (gates the main agent's spinners).
    pub turn_active: bool,
}

impl AgentPeekData {
    /// Creates peek data for `info` and its assigned `task` prompt.
    pub fn new(info: AgentInfo, task: impl Into<String>) -> Self {
        let elapsed_ms = info.duration_ms(info.finished_at_ms.unwrap_or(info.started_at_ms));
        Self {
            info,
            task: task.into(),
            cost_usd: None,
            elapsed_ms,
            transcript: Vec::new(),
            max_rows: DEFAULT_PEEK_ROWS,
            turn_active: false,
        }
    }

    /// Sets the cumulative cost in USD.
    pub fn cost_usd(mut self, cost_usd: f64) -> Self {
        self.cost_usd = Some(cost_usd);
        self
    }

    /// Sets an explicit elapsed duration in milliseconds.
    pub fn elapsed_ms(mut self, elapsed_ms: u64) -> Self {
        self.elapsed_ms = elapsed_ms;
        self
    }

    /// Computes elapsed duration from `info` relative to `now_ms`.
    pub fn now_ms(mut self, now_ms: u64) -> Self {
        self.elapsed_ms = self.info.duration_ms(now_ms);
        self
    }

    /// Supplies the subagent's transcript items (tail `max_rows` entries are displayed).
    pub fn transcript(mut self, transcript: Vec<TranscriptItem>) -> Self {
        self.transcript = transcript;
        self
    }

    /// Caps the number of trailing entries displayed inside the peek body.
    pub fn max_rows(mut self, max_rows: usize) -> Self {
        self.max_rows = max_rows;
        self
    }

    /// Sets whether the main session's turn is live.
    pub fn turn_active(mut self, turn_active: bool) -> Self {
        self.turn_active = turn_active;
        self
    }
}

/// Visual tone for a plain-text non-tool row inside [`super::AgentPeek`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeekMessageKind {
    Assistant,
    User,
    Reasoning,
    Notice(ToastLevel),
    Question,
    AgentExchange,
    Images,
}

/// Compact transcript entry rendered by [`super::AgentPeek`].
#[derive(Clone, Debug, PartialEq)]
pub enum PeekEntry {
    Tool(Box<ToolCallRow>),
    ToolGroup(ToolGroup),
    Message {
        id: String,
        kind: PeekMessageKind,
        text: String,
    },
    Permission {
        id: String,
        title: String,
        detail: String,
    },
}

/// Whether `agent` is working right now: the flag its spinners animate on. The main
/// agent's status can outlast a cancelled turn, so it also needs `turn_active`.
pub fn agent_works(agent: &AgentInfo, turn_active: bool) -> bool {
    agent.status.is_active() && (turn_active || !agent.id.is_main())
}

/// Human-readable status chip label for `AgentStatus`.
pub fn agent_status_label(status: AgentStatus) -> String {
    match status {
        AgentStatus::Idle => t!("overlay-peek-status-idle"),
        AgentStatus::Thinking => t!("overlay-peek-status-thinking"),
        AgentStatus::RunningTool => t!("overlay-peek-status-running"),
        AgentStatus::WaitingApproval => t!("overlay-peek-status-waiting-approval"),
        AgentStatus::WaitingParent => t!("overlay-peek-status-waiting-parent"),
        AgentStatus::Finished => t!("overlay-peek-status-finished"),
        AgentStatus::Failed => t!("overlay-peek-status-failed"),
        AgentStatus::Stopped => t!("overlay-peek-status-stopped"),
    }
}

/// Converts `transcript` into grouped [`PeekEntry`] items (reusing `group_consecutive_calls`)
/// and returns `(last_n_entries, omitted_earlier_count)`.
pub fn build_peek_entries(
    transcript: &[TranscriptItem],
    max_rows: usize,
) -> (Vec<PeekEntry>, usize) {
    let mut entries: Vec<PeekEntry> = Vec::new();
    let mut pending_tools: Vec<ToolCallRow> = Vec::new();

    for item in transcript {
        if let Some(tool_row) = ToolCallRow::from_transcript_item(item) {
            pending_tools.push(tool_row);
            continue;
        }
        flush_tools(&mut pending_tools, &mut entries);
        if let Some(entry) = map_non_tool_item(item) {
            entries.push(entry);
        }
    }
    flush_tools(&mut pending_tools, &mut entries);

    let total = entries.len();
    let omitted = total.saturating_sub(max_rows);
    let trailing = entries.split_off(omitted);
    (trailing, omitted)
}

fn flush_tools(pending: &mut Vec<ToolCallRow>, out: &mut Vec<PeekEntry>) {
    if pending.is_empty() {
        return;
    }
    for grouped in group_consecutive_calls(std::mem::take(pending)) {
        match grouped {
            GroupedTranscriptEntry::Single(row) => out.push(PeekEntry::Tool(row)),
            GroupedTranscriptEntry::Group(group) => out.push(PeekEntry::ToolGroup(group)),
        }
    }
}

fn map_non_tool_item(item: &TranscriptItem) -> Option<PeekEntry> {
    let seq = item.seq;
    let id = format!("seq-{seq}");
    match &item.kind {
        TranscriptKind::User { text } => {
            let text = cap_peek_text(text);
            (!text.is_empty()).then_some(PeekEntry::Message {
                id,
                kind: PeekMessageKind::User,
                text,
            })
        }
        TranscriptKind::Assistant { text, .. } => {
            let text = cap_peek_text(text);
            (!text.is_empty()).then_some(PeekEntry::Message {
                id,
                kind: PeekMessageKind::Assistant,
                text,
            })
        }
        TranscriptKind::Reasoning { text, .. } => {
            let text = cap_peek_text(text);
            (!text.is_empty()).then_some(PeekEntry::Message {
                id,
                kind: PeekMessageKind::Reasoning,
                text,
            })
        }
        TranscriptKind::Notice { level, text } => {
            let display = if matches!(level, ToastLevel::Error | ToastLevel::Warn) {
                crate::widgets::format_error_text(text).summary
            } else {
                text.clone()
            };
            Some(PeekEntry::Message {
                id,
                kind: PeekMessageKind::Notice(*level),
                text: cap_peek_text(&display),
            })
        }
        TranscriptKind::Permission(req) => Some(PeekEntry::Permission {
            id,
            title: req.title.clone(),
            detail: cap_peek_text(&req.detail),
        }),
        TranscriptKind::Question { question, answer } => {
            let prompt = &question.question;
            let text = match answer {
                Some(_) => t!("overlay-peek-question-answered", prompt = prompt),
                None => t!("overlay-peek-question-asking", prompt = prompt),
            };
            Some(PeekEntry::Message {
                id,
                kind: PeekMessageKind::Question,
                text: cap_peek_text(&text),
            })
        }
        TranscriptKind::Images { images } => Some(PeekEntry::Message {
            id,
            kind: PeekMessageKind::Images,
            text: t!("overlay-peek-images", count = images.len()),
        }),
        // A subagent never gets attachments; the user's chips are the main transcript's.
        TranscriptKind::Files { .. } => None,
        TranscriptKind::AgentMessage {
            subagent_name,
            text,
            ..
        } => Some(PeekEntry::Message {
            id,
            kind: PeekMessageKind::AgentExchange,
            text: cap_peek_text(&format!("{subagent_name}: {text}")),
        }),
        TranscriptKind::ToolCall { .. } | TranscriptKind::BashCommand { .. } => None,
    }
}

fn cap_peek_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= PEEK_MESSAGE_MAX_CHARS {
        return trimmed.to_owned();
    }
    let prefix = truncate_chars(trimmed, PEEK_MESSAGE_MAX_CHARS.saturating_sub(1));
    format!("{prefix}…")
}

/// Inserts or updates `item` in `transcript` by `seq`, returning `true` only if `transcript` changed.
pub fn upsert_transcript_item(transcript: &mut Vec<TranscriptItem>, item: TranscriptItem) -> bool {
    if let Some(existing) = transcript.iter_mut().find(|cur| cur.seq == item.seq) {
        if *existing == item {
            return false;
        }
        *existing = item;
        return true;
    }
    if transcript.last().is_none_or(|last| last.seq <= item.seq) {
        transcript.push(item);
    } else {
        let pos = transcript.partition_point(|cur| cur.seq < item.seq);
        transcript.insert(pos, item);
    }
    true
}

/// Replaces `transcript` with `next`, returning `true` only if the contents changed.
pub fn set_transcript_if_changed(
    transcript: &mut Vec<TranscriptItem>,
    next: Vec<TranscriptItem>,
) -> bool {
    if *transcript == next {
        false
    } else {
        *transcript = next;
        true
    }
}
