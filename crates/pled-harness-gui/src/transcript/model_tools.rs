//! Tool-call projection for [`super::model::build_timeline`]: single rows and
//! folded exploration groups.

use pled_harness_app::state::transcript::Transcript;
use pled_harness_app::state::{Cell, CellKind};
use pled_harness_types::{CallId, TaskId};

use crate::app::{GuiTranscriptRender, TaskTailCache, ToolDetailsCache};

use super::model::{TimelineEntry, TimelineEntryKind, TimelineKey, mix_hash};
use super::tools::{ToolCallRow, ToolGroup, ToolRowStatus};

pub(super) fn build_tool_row(
    cell: &Cell,
    call_id: Option<&CallId>,
    transcript: &Transcript<GuiTranscriptRender>,
    details_cache: &ToolDetailsCache,
    task_tails: &TaskTailCache,
    turn_active: bool,
) -> Option<(ToolCallRow, u64)> {
    let CellKind::Item(kind) = &cell.kind else {
        return None;
    };
    let mut row = ToolCallRow::from_transcript(kind)?;
    let mut ver = u64::from(cell.version);
    if let Some(stream_view) = transcript.tool_streams.get(cell.id) {
        ver = mix_hash(
            ver,
            (stream_view.text.len() as u64) ^ (stream_view.dropped as u64),
        );
        row = row.with_streamed_output(stream_view.text);
    }
    // A backgrounded call reports how its task ended, not the `running` it was
    // recorded with.
    if let Some(task) = row.background_task.as_mut()
        && let Some(outcome) = transcript.task_outcome(&TaskId::new(task.id.as_str()))
    {
        task.outcome = Some(outcome);
        // A finished command shows what it printed; the row redraws when the tail arrives.
        task.tail = task_tails.get(&TaskId::new(task.id.as_str())).cloned();
        ver = mix_hash(ver, task_tails.version());
    }
    if let Some(cid) = call_id
        && let Some(details) = details_cache.get(cid)
    {
        ver = mix_hash(ver, details_cache.version());
        row = row.with_details(details);
    }
    // A running row's look (spinner, edit skeleton) follows the turn: re-measure it
    // when the turn ends under it.
    if row.status == ToolRowStatus::Running {
        ver = mix_hash(ver, u64::from(turn_active));
    }
    Some((row, ver))
}

pub(super) fn flush_pending_tools(
    pending: &mut Vec<(u64, u64, Option<CallId>, ToolCallRow)>,
    out: &mut Vec<TimelineEntry>,
) {
    if pending.is_empty() {
        return;
    }
    if pending.len() == 1 {
        let Some((cell_id, version, call_id, row)) = pending.pop() else {
            return;
        };
        out.push(TimelineEntry::new(
            TimelineKey::Tool(cell_id),
            version,
            TimelineEntryKind::Tool {
                cell_id,
                call_id,
                row: Box::new(row),
            },
        ));
        return;
    }

    let drained = std::mem::take(pending);
    let first_cell_id = drained[0].0;
    let mut ver_hash = drained.len() as u64;
    let mut rows = Vec::with_capacity(drained.len());
    for (cell_id, ver, _, row) in drained {
        ver_hash = mix_hash(ver_hash, cell_id ^ ver);
        rows.push(row);
    }
    out.push(TimelineEntry::new(
        TimelineKey::ToolGroup(first_cell_id),
        ver_hash,
        TimelineEntryKind::ToolGroup {
            first_cell_id,
            group: ToolGroup::from_items(rows),
        },
    ));
}
