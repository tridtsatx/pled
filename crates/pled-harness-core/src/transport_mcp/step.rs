//! Per-step transcript accumulation and cell-update helpers for external turns.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use pled_harness_types::{
    CallId, Event, ToolStatus, TranscriptItem, TranscriptKind, truncate_head_tail,
};
use serde_json::Value;

use crate::agent::Agent;
use crate::session::Session;
use crate::transcript::DeltaCoalescer;

/// Display cap for streamed-args cell preview (mirrors `turn/stream.rs`).
const ARGS_PREVIEW_CAP: usize = 6_000;

/// One tool call still receiving streamed argument deltas from the transport.
pub(super) struct BuildingTool {
    pub(super) call_id: CallId,
    pub(super) name: String,
    pub(super) args: String,
    pub(super) args_capped: bool,
    pub(super) item_seq: u64,
    pub(super) coalescer: DeltaCoalescer,
}

/// One streamed tool call already committed into an assistant `Message` and
/// awaiting its corresponding MCP `tools/call`.
#[derive(Clone, Debug)]
pub(super) struct StreamedTool {
    pub(super) call_id: CallId,
    pub(super) name: String,
    pub(super) input: Value,
    pub(super) item_seq: u64,
}

/// One MCP `tools/call` that arrived before the stream emitted its
/// `ToolCallStart` (e.g. Antigravity ACP race). Kept briefly so the late stream
/// event adopts it instead of allocating a duplicate cell and `ToolUse`.
#[derive(Clone, Debug)]
pub(super) struct SynthesizedTool {
    pub(super) name: String,
    pub(super) input: Value,
}

/// A streamed `ToolCallStart` held off from creating a transcript cell while
/// checking whether its arguments match a previously synthesized MCP call.
#[derive(Clone, Debug)]
pub(super) struct TentativeAdoption {
    pub(super) call_id: CallId,
    pub(super) name: String,
    pub(super) args: String,
    pub(super) args_capped: bool,
}

/// Accumulated output of the current assistant step inside an external turn.
#[derive(Default)]
pub(super) struct StepBuffer {
    pub(super) items: crate::agent::StreamItems,
    pub(super) text_coalescer: DeltaCoalescer,
    pub(super) reasoning_coalescer: DeltaCoalescer,
    pub(super) assistant_item_seq: Option<u64>,
    pub(super) reasoning_item_seq: Option<u64>,
    pub(super) text_acc: String,
    pub(super) reasoning_acc: String,
    pub(super) reasoning_signature: Option<String>,
    pub(super) building_tools: BTreeMap<u32, BuildingTool>,
    /// `call_id -> cell seq` so retries/duplicates reuse one cell.
    pub(super) tool_call_seqs: HashMap<CallId, u64>,
    /// Committed streamed calls waiting to pair with incoming MCP `tools/call`.
    pub(super) unmatched_calls: VecDeque<StreamedTool>,
    /// Synthesized MCP calls waiting to be adopted by a late `ToolCallStart`.
    pub(super) synthesized_calls: VecDeque<SynthesizedTool>,
    /// Streamed `ToolCallStart`s held back until args confirm or reject adoption.
    pub(super) tentative_adoptions: BTreeMap<u32, TentativeAdoption>,
    /// Stream call ids already adopted into a synthesized call (ignores duplicate starts).
    pub(super) adopted_stream_ids: VecDeque<CallId>,
}

pub(super) fn add_tool_cell(
    session: &Session,
    agent: &Agent,
    step: &mut StepBuffer,
    id: &CallId,
    name: &str,
) -> u64 {
    let seq = step.items.next(agent);
    let item = TranscriptItem {
        seq,
        agent: agent.id(),
        ts_ms: pled_harness_types::now_ms(),
        kind: TranscriptKind::ToolCall {
            call_id: id.clone(),
            name: name.to_owned(),
            title: name.to_owned(),
            intent: None,
            status: ToolStatus::Running,
            preview: String::new(),
            diff: None,
            duration_ms: None,
            task: None,
        },
    };
    agent
        .transcript
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .upsert(item.clone());
    session.events.emit(Event::ItemAdded(item));
    seq
}

/// Allocate (or reuse) a transcript cell for `id` and insert it into `step.building_tools`.
#[allow(clippy::too_many_arguments)]
pub(super) fn allocate_building_tool(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    step: &mut StepBuffer,
    index: u32,
    id: CallId,
    name: String,
    args: String,
    args_capped: bool,
) {
    let item_seq = match step.tool_call_seqs.get(&id) {
        Some(seq) => *seq,
        None => {
            let seq = add_tool_cell(session, agent, step, &id, &name);
            step.tool_call_seqs.insert(id.clone(), seq);
            seq
        }
    };
    step.building_tools.retain(|_, b| b.call_id != id);
    step.building_tools.insert(
        index,
        BuildingTool {
            call_id: id,
            name,
            args,
            args_capped,
            item_seq,
            coalescer: DeltaCoalescer::new(),
        },
    );
}

pub(super) fn emit_building_tool_update(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    building: &BuildingTool,
) {
    let mut preview = truncate_head_tail(&building.args, ARGS_PREVIEW_CAP);
    if building.args_capped {
        preview.push_str("\n…[arguments truncated at 1 MiB]");
    }
    let item = TranscriptItem {
        seq: building.item_seq,
        agent: agent.id(),
        ts_ms: pled_harness_types::now_ms(),
        kind: TranscriptKind::ToolCall {
            call_id: building.call_id.clone(),
            name: building.name.clone(),
            title: building.name.clone(),
            intent: None,
            status: ToolStatus::Running,
            preview,
            diff: None,
            duration_ms: None,
            task: None,
        },
    };
    agent
        .transcript
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .upsert(item.clone());
    session.events.emit(Event::ItemUpdated(item));
}

pub(super) fn flush_and_close_text_cells(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    step: &mut StepBuffer,
) {
    if let Some(flush) = step.text_coalescer.take()
        && let Some(seq) = step.assistant_item_seq
    {
        session.events.emit(Event::TextDelta {
            agent: agent.id(),
            item_seq: seq,
            text: flush,
        });
    }
    if let Some(flush) = step.reasoning_coalescer.take()
        && let Some(seq) = step.reasoning_item_seq
    {
        session.events.emit(Event::ReasoningDelta {
            agent: agent.id(),
            item_seq: seq,
            text: flush,
        });
    }
    if let Some(seq) = step.reasoning_item_seq.take() {
        let item = TranscriptItem {
            seq,
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::Reasoning {
                text: step.reasoning_acc.clone(),
                complete: true,
            },
        };
        agent
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .upsert(item.clone());
        session.events.emit(Event::ItemUpdated(item));
    }
    if let Some(seq) = step.assistant_item_seq.take() {
        let item = TranscriptItem {
            seq,
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::Assistant {
                text: step.text_acc.clone(),
                complete: true,
            },
        };
        agent
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .upsert(item.clone());
        session.events.emit(Event::ItemUpdated(item));
    }
}

/// Ends cells whose calls were still streaming arguments. Takes them by value:
/// the caller drops the step lock first, the inspection write awaits.
pub(super) async fn fail_building_tools(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    building_tools: BTreeMap<u32, BuildingTool>,
) {
    for building in building_tools.into_values() {
        let input = if building.args.trim().is_empty() {
            Value::Object(serde_json::Map::new())
        } else {
            serde_json::from_str(&building.args)
                .unwrap_or_else(|_| Value::String(building.args.clone()))
        };
        crate::tool_inspection::record_unrun_call(
            session,
            &agent.id(),
            &building.call_id,
            &building.name,
            &input,
            "cancelled",
        )
        .await;
        let item = TranscriptItem {
            seq: building.item_seq,
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::ToolCall {
                call_id: building.call_id,
                name: building.name.clone(),
                title: building.name,
                intent: None,
                status: ToolStatus::Error,
                preview: "cancelled".to_string(),
                diff: None,
                duration_ms: None,
                task: None,
            },
        };
        agent
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .upsert(item.clone());
        session.events.emit(Event::ItemUpdated(item));
    }
}
