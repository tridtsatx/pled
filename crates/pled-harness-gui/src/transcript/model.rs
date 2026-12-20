//! Pure projection from `pled-harness-app`'s [`Transcript`] into [`TimelineEntry`] rows.

use std::collections::HashSet;
use std::time::Instant;

use pled_harness_app::state::stats::CellStats;
use pled_harness_app::state::{
    BackgroundResult, CellKind, PendingQuestions, PermExplain, Transcript,
};
use pled_harness_i18n::t;
use pled_harness_types::{
    AgentId, AgentMessageDirection, AgentReply, CallId, FileRef, ImageRef, PermissionRequest,
    Question, QuestionAnswer, QuestionId, ToastLevel, TranscriptKind,
};

use crate::app::{GuiTranscriptRender, TaskTailCache, ToolDetailsCache};

use super::model_tools::{build_tool_row, flush_pending_tools};
use super::tools::{ToolCallRow, ToolGroup, is_groupable_tool};

/// Stable logical identity of one rendered timeline row (independent of content version).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TimelineKey {
    HistoryBanner,
    User(u64),
    Assistant(u64),
    Thinking(u64),
    Tool(u64),
    ToolGroup(u64),
    Permission(u64),
    PendingQuestions,
    AnsweredQuestion(u64),
    Notice(u64),
    WarnBlock(u64),
    BackgroundResult(u64),
    AgentMessage(u64),
    TurnEnd(u64),
    Working,
}

/// One projected row rendered inside `gpui::list`.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineEntry {
    pub key: TimelineKey,
    pub version: u64,
    pub kind: TimelineEntryKind,
}

impl TimelineEntry {
    pub(super) fn new(key: TimelineKey, version: u64, kind: TimelineEntryKind) -> Self {
        Self { key, version, kind }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TimelineEntryKind {
    HistoryBanner {
        loading: bool,
    },
    User {
        cell_id: u64,
        turn_number: usize,
        text: String,
        ts_ms: u64,
        images: Vec<ImageRef>,
        /// Files and folders the message attached, drawn as chips.
        files: Vec<FileRef>,
    },
    Assistant {
        cell_id: u64,
        text: String,
        complete: bool,
        ts_ms: u64,
    },
    Thinking {
        cell_id: u64,
        text: String,
        complete: bool,
        duration_label: Option<String>,
        wait_label: Option<String>,
        /// Wall-clock start (Unix ms) of the thought; 0 when unknown.
        ts_ms: u64,
    },
    Tool {
        cell_id: u64,
        call_id: Option<CallId>,
        row: Box<ToolCallRow>,
    },
    ToolGroup {
        first_cell_id: u64,
        group: ToolGroup,
    },
    Permission {
        cell_id: u64,
        request: Box<PermissionRequest>,
        explain: Option<PermExplain>,
    },
    PendingQuestions {
        questions: Vec<Question>,
    },
    AnsweredQuestion {
        cell_id: u64,
        question: Box<Question>,
        answer: QuestionAnswer,
    },
    Notice {
        cell_id: u64,
        level: ToastLevel,
        text: String,
    },
    WarnBlock {
        cell_id: u64,
        text: String,
    },
    BackgroundResult {
        cell_id: u64,
        result: BackgroundResult,
    },
    AgentMessage {
        cell_id: u64,
        subagent: AgentId,
        subagent_name: String,
        direction: AgentMessageDirection,
        text: String,
        reply: Option<AgentReply>,
    },
    TurnEnd {
        cell_id: u64,
        stats: CellStats,
    },
    Working {
        label: String,
        /// When the turn started, for the live elapsed timer.
        started_at: Option<Instant>,
        /// The turn is blocked on a permission prompt.
        awaiting_approval: bool,
        /// Estimated output tokens of the turn so far (reasoning + answer).
        tokens: u64,
        /// The session's reasoning effort ("xhigh"), when the model has one.
        effort: Option<String>,
    },
}

/// Snapshot inputs needed to project the transcript without coupling to GPUI `App`.
pub struct TimelineBuildInput<'a> {
    pub transcript: &'a Transcript<GuiTranscriptRender>,
    pub tool_details: &'a ToolDetailsCache,
    pub task_tails: &'a TaskTailCache,
    pub pending_questions: &'a PendingQuestions,
    pub turn_active: bool,
    pub working_label: Option<&'a str>,
    pub wait_label: Option<&'a str>,
    pub turn_started_at: Option<Instant>,
    /// Reasoning effort of the session, shown on the working row.
    pub effort: Option<&'a str>,
}

/// Projects `input` into an ordered list of [`TimelineEntry`] items ready for `gpui::list`.
pub fn build_timeline(input: &TimelineBuildInput<'_>) -> Vec<TimelineEntry> {
    let mut entries = Vec::with_capacity(input.transcript.cells.len() + 2);
    if input.transcript.has_more_history || input.transcript.loading_history {
        let loading = input.transcript.loading_history;
        entries.push(TimelineEntry::new(
            TimelineKey::HistoryBanner,
            u64::from(loading),
            TimelineEntryKind::HistoryBanner { loading },
        ));
    }

    let mut active_questions: Vec<Question> = Vec::new();
    let mut active_question_ids: HashSet<QuestionId> = HashSet::new();
    if let Some(current) = input.pending_questions.current()
        && active_question_ids.insert(current.id.clone())
    {
        active_questions.push(current.clone());
    }

    let mut pending_tools: Vec<(u64, u64, Option<CallId>, ToolCallRow)> = Vec::new();
    let cells = &input.transcript.cells;
    let mut idx = 0usize;
    let mut turn_number = 0usize;

    while idx < cells.len() {
        let cell = &cells[idx];
        match &cell.kind {
            CellKind::Gap
            | CellKind::Item(TranscriptKind::Images { .. } | TranscriptKind::Files { .. }) => {}
            CellKind::Item(TranscriptKind::User { text }) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                turn_number += 1;
                let mut images = Vec::new();
                let mut files = Vec::new();
                let mut version = u64::from(cell.version);
                // The rows right after the message are its images and its files.
                while let Some(next_cell) = cells.get(idx + 1) {
                    match &next_cell.kind {
                        CellKind::Item(TranscriptKind::Images { images: next }) => {
                            images = next.clone();
                        }
                        CellKind::Item(TranscriptKind::Files { files: next }) => {
                            files = next.clone();
                        }
                        CellKind::Item(
                            TranscriptKind::User { .. }
                            | TranscriptKind::Assistant { .. }
                            | TranscriptKind::Reasoning { .. }
                            | TranscriptKind::ToolCall { .. }
                            | TranscriptKind::Notice { .. }
                            | TranscriptKind::Permission(_)
                            | TranscriptKind::Question { .. }
                            | TranscriptKind::BashCommand { .. }
                            | TranscriptKind::AgentMessage { .. },
                        )
                        | CellKind::Gap
                        | CellKind::BackgroundResult(_)
                        | CellKind::WarnBlock(_) => break,
                    }
                    version = mix_hash(version, next_cell.id ^ u64::from(next_cell.version));
                    idx += 1;
                }
                entries.push(TimelineEntry::new(
                    TimelineKey::User(cell.id),
                    version,
                    TimelineEntryKind::User {
                        cell_id: cell.id,
                        turn_number,
                        text: text.clone(),
                        ts_ms: cell.ts_ms,
                        images,
                        files,
                    },
                ));
            }
            CellKind::Item(TranscriptKind::Assistant { text, complete }) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                let version = mix_hash(
                    u64::from(cell.version),
                    (text.len() as u64) ^ u64::from(*complete),
                );
                entries.push(TimelineEntry::new(
                    TimelineKey::Assistant(cell.id),
                    version,
                    TimelineEntryKind::Assistant {
                        cell_id: cell.id,
                        text: text.clone(),
                        complete: *complete,
                        ts_ms: cell.ts_ms,
                    },
                ));
                if let Some(stats) = cell.stats {
                    entries.push(TimelineEntry::new(
                        TimelineKey::TurnEnd(cell.id),
                        u64::from(cell.version),
                        TimelineEntryKind::TurnEnd {
                            cell_id: cell.id,
                            stats,
                        },
                    ));
                }
            }
            CellKind::Item(TranscriptKind::Reasoning { text, complete }) => {
                if !text.trim().is_empty() {
                    flush_pending_tools(&mut pending_tools, &mut entries);
                    let active_wait = (!*complete)
                        .then_some(input.wait_label)
                        .flatten()
                        .map(ToOwned::to_owned);
                    let mut version = mix_hash(
                        u64::from(cell.version),
                        (text.len() as u64) ^ u64::from(*complete),
                    );
                    if let Some(wait) = &active_wait {
                        version = mix_hash(version, wait.len() as u64);
                    }
                    entries.push(TimelineEntry::new(
                        TimelineKey::Thinking(cell.id),
                        version,
                        TimelineEntryKind::Thinking {
                            cell_id: cell.id,
                            text: text.clone(),
                            complete: *complete,
                            duration_label: cell.stats.map(CellStats::render),
                            wait_label: active_wait,
                            ts_ms: cell.ts_ms,
                        },
                    ));
                }
            }
            CellKind::Item(TranscriptKind::ToolCall { call_id, .. }) => {
                if let Some((row, ver)) = build_tool_row(
                    cell,
                    Some(call_id),
                    input.transcript,
                    input.tool_details,
                    input.task_tails,
                    input.turn_active,
                ) {
                    if is_groupable_tool(&row) {
                        pending_tools.push((cell.id, ver, Some(call_id.clone()), row));
                    } else {
                        flush_pending_tools(&mut pending_tools, &mut entries);
                        entries.push(TimelineEntry::new(
                            TimelineKey::Tool(cell.id),
                            ver,
                            TimelineEntryKind::Tool {
                                cell_id: cell.id,
                                call_id: Some(call_id.clone()),
                                row: Box::new(row),
                            },
                        ));
                    }
                }
            }
            CellKind::Item(TranscriptKind::BashCommand { .. }) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                if let Some((mut row, ver)) = build_tool_row(
                    cell,
                    None,
                    input.transcript,
                    input.tool_details,
                    input.task_tails,
                    input.turn_active,
                ) {
                    if row.id.is_empty() {
                        row.id = format!("bash-{}", cell.id);
                    }
                    entries.push(TimelineEntry::new(
                        TimelineKey::Tool(cell.id),
                        ver,
                        TimelineEntryKind::Tool {
                            cell_id: cell.id,
                            call_id: None,
                            row: Box::new(row),
                        },
                    ));
                }
            }
            CellKind::Item(TranscriptKind::Permission(req)) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                let explain_hash = match &cell.perm_explain {
                    None => 0,
                    Some(PermExplain::Requested) => 1,
                    Some(PermExplain::Done { text, .. }) => 2 + text.len() as u64,
                };
                entries.push(TimelineEntry::new(
                    TimelineKey::Permission(cell.id),
                    mix_hash(u64::from(cell.version), explain_hash),
                    TimelineEntryKind::Permission {
                        cell_id: cell.id,
                        request: Box::new(req.clone()),
                        explain: cell.perm_explain.clone(),
                    },
                ));
            }
            CellKind::Item(TranscriptKind::Question { question, answer }) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                if let Some(ans) = answer {
                    entries.push(TimelineEntry::new(
                        TimelineKey::AnsweredQuestion(cell.id),
                        u64::from(cell.version),
                        TimelineEntryKind::AnsweredQuestion {
                            cell_id: cell.id,
                            question: Box::new(question.clone()),
                            answer: ans.clone(),
                        },
                    ));
                } else if !input.pending_questions.is_empty()
                    && active_question_ids.insert(question.id.clone())
                {
                    active_questions.push(question.clone());
                } else if input.pending_questions.is_empty() {
                    entries.push(TimelineEntry::new(
                        TimelineKey::AnsweredQuestion(cell.id),
                        u64::from(cell.version),
                        TimelineEntryKind::AnsweredQuestion {
                            cell_id: cell.id,
                            question: Box::new(question.clone()),
                            answer: QuestionAnswer {
                                selected: Vec::new(),
                                free_text: Some(t!("transcript-question-waiting")),
                                cancelled: false,
                            },
                        },
                    ));
                }
            }
            CellKind::Item(TranscriptKind::Notice { level, text }) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                entries.push(TimelineEntry::new(
                    TimelineKey::Notice(cell.id),
                    u64::from(cell.version),
                    TimelineEntryKind::Notice {
                        cell_id: cell.id,
                        level: *level,
                        text: text.clone(),
                    },
                ));
            }
            CellKind::Item(TranscriptKind::AgentMessage {
                subagent,
                subagent_name,
                direction,
                text,
                reply,
            }) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                entries.push(TimelineEntry::new(
                    TimelineKey::AgentMessage(cell.id),
                    mix_hash(u64::from(cell.version), u64::from(reply.is_some())),
                    TimelineEntryKind::AgentMessage {
                        cell_id: cell.id,
                        subagent: subagent.clone(),
                        subagent_name: subagent_name.clone(),
                        direction: *direction,
                        text: text.clone(),
                        reply: reply.clone(),
                    },
                ));
            }
            CellKind::WarnBlock(text) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                entries.push(TimelineEntry::new(
                    TimelineKey::WarnBlock(cell.id),
                    u64::from(cell.version),
                    TimelineEntryKind::WarnBlock {
                        cell_id: cell.id,
                        text: text.clone(),
                    },
                ));
            }
            CellKind::BackgroundResult(result) => {
                flush_pending_tools(&mut pending_tools, &mut entries);
                entries.push(TimelineEntry::new(
                    TimelineKey::BackgroundResult(cell.id),
                    u64::from(cell.version),
                    TimelineEntryKind::BackgroundResult {
                        cell_id: cell.id,
                        result: result.clone(),
                    },
                ));
            }
        }
        idx += 1;
    }

    flush_pending_tools(&mut pending_tools, &mut entries);

    if !active_questions.is_empty() {
        let mut q_ver = active_questions.len() as u64;
        for q in &active_questions {
            q_ver = mix_hash(q_ver, q.id.as_str().len() as u64 ^ q.created_at_ms);
        }
        entries.push(TimelineEntry::new(
            TimelineKey::PendingQuestions,
            q_ver,
            TimelineEntryKind::PendingQuestions {
                questions: active_questions,
            },
        ));
    }

    if input.turn_active {
        let label = input
            .wait_label
            .or(input.working_label)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| t!("transcript-phase-thinking"));
        let awaiting_approval = input.transcript.pending_permissions() > 0;
        let tokens = input.transcript.turn_output_tokens();
        // The timer animates on its own; the token count re-renders the row in
        // 50-token steps so a fast stream does not rebuild it on every chunk.
        let ver = mix_hash(
            mix_hash(label.len() as u64, u64::from(awaiting_approval)),
            tokens / 50,
        );
        entries.push(TimelineEntry::new(
            TimelineKey::Working,
            ver,
            TimelineEntryKind::Working {
                label,
                started_at: input.turn_started_at,
                awaiting_approval,
                tokens,
                effort: input.effort.map(ToOwned::to_owned),
            },
        ));
    }

    entries
}

pub(super) fn mix_hash(a: u64, b: u64) -> u64 {
    a.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(b ^ (a >> 17))
}
