//! Tool-call projection for [`super::model::build_timeline`]: single rows and
//! folded exploration groups.

use pled_harness_app::state::transcript::Transcript;
use pled_harness_app::state::{Cell, CellKind};
use pled_harness_i18n::t;
use pled_harness_types::{CallId, TaskId, TaskInfo, TaskStatus};

use crate::app::{GuiTranscriptRender, TaskTailCache, ToolDetailsCache};

use super::cells_extra::single_line_label;
use super::model::{TimelineBuildInput, TimelineEntry, TimelineEntryKind, TimelineKey, mix_hash};
use super::thinking::instant_of;
use super::tools::{ToolCallRow, ToolGroup, ToolRowStatus};

pub(super) fn build_tool_row(
    cell: &Cell,
    call_id: Option<&CallId>,
    transcript: &Transcript<GuiTranscriptRender>,
    details_cache: &ToolDetailsCache,
    task_tails: &TaskTailCache,
    rail_tasks: &[TaskInfo],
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
    if let Some(task) = row.background_task.as_mut() {
        let task_id = TaskId::new(task.id.as_str());
        if let Some(outcome) = transcript.task_outcome(&task_id) {
            task.outcome = Some(outcome);
            // A finished command shows what it printed; the row redraws when the tail arrives.
            task.tail = task_tails.state(&task_id).cloned();
            ver = mix_hash(ver, task_tails.version());
        } else if let Some(info) = rail_tasks
            .iter()
            .find(|info| info.id == task_id && info.status == TaskStatus::Running)
        {
            // Still running: the chip and the bar follow its live progress.
            task.live = true;
            ver = mix_hash(ver, 1);
            let progress = info.progress.as_ref();
            task.progress_percent = progress
                .and_then(|p| p.percent_known())
                .map(|percent| percent.round() as u8);
            task.progress_label = progress.and_then(|p| p.short_label());
            let label_hash = task.progress_label.as_deref().map_or(0, text_hash);
            ver = mix_hash(
                ver,
                mix_hash(
                    u64::from(task.progress_percent.unwrap_or(u8::MAX)),
                    label_hash,
                ),
            );
        }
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

/// A stable hash of `text`'s bytes (a label's length alone misses an edit in place).
pub(super) fn text_hash(text: &str) -> u64 {
    text.bytes().fold(text.len() as u64, |hash, byte| {
        mix_hash(hash, u64::from(byte))
    })
}

/// The trailing working row: the live turn's, or, once the turn is over, the wait on
/// the main agent's running background tasks (the model sleeps until one reports).
pub(super) fn working_entry(input: &TimelineBuildInput<'_>) -> Option<TimelineEntry> {
    if !input.turn_active {
        return background_wait_entry(input.rail_tasks);
    }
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
        mix_hash(text_hash(&label), u64::from(awaiting_approval)),
        tokens / 50,
    );
    Some(TimelineEntry::new(
        TimelineKey::Working,
        ver,
        TimelineEntryKind::Working {
            label,
            started_at: input.turn_started_at,
            awaiting_approval,
            tokens,
            effort: input.effort.map(ToOwned::to_owned),
        },
    ))
}

fn background_wait_entry(rail_tasks: &[TaskInfo]) -> Option<TimelineEntry> {
    let running: Vec<&TaskInfo> = rail_tasks
        .iter()
        .filter(|task| {
            task.backgrounded && task.owner.is_main() && task.status == TaskStatus::Running
        })
        .collect();
    let earliest = running.iter().min_by_key(|task| task.started_at_ms)?;
    let label = match running.as_slice() {
        [only] => t!(
            "transcript-working-waiting-task",
            label = single_line_label(&only.label)
        ),
        many => t!("transcript-working-waiting-tasks", count = many.len()),
    };
    let ver = running.iter().fold(text_hash(&label), |hash, task| {
        mix_hash(hash, text_hash(task.id.as_str()))
    });
    let now_ms = pled_harness_types::time::now_ms();
    Some(TimelineEntry::new(
        TimelineKey::Working,
        ver,
        TimelineEntryKind::Working {
            label,
            started_at: instant_of(earliest.started_at_ms, now_ms),
            awaiting_approval: false,
            tokens: 0,
            effort: None,
        },
    ))
}
