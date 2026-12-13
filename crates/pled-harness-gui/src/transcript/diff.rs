//! Minimal `gpui::ListState` diff computation and tool toggle targeting over [`TimelineEntry`].

use std::ops::Range;

use super::model::{TimelineEntry, TimelineEntryKind};

/// Minimal mutation to apply to `gpui::ListState` when transitioning `old -> new`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelinePatch {
    Noop,
    Reset(usize),
    Remeasure(Range<usize>),
    Splice {
        old_range: Range<usize>,
        new_count: usize,
    },
}

/// Target toggled by `Ctrl+O` (expand/collapse the most recent tool row or group).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolToggleTarget {
    Tool(u64),
    Group(u64),
}

/// Computes the minimal [`TimelinePatch`] required to update `gpui::ListState` from `old` to `new`.
pub fn diff_timeline(
    old: &[TimelineEntry],
    new: &[TimelineEntry],
    force_reset: bool,
) -> TimelinePatch {
    if force_reset || (old.is_empty() && !new.is_empty()) || new.is_empty() {
        if old.is_empty() && new.is_empty() {
            return TimelinePatch::Noop;
        }
        return TimelinePatch::Reset(new.len());
    }

    let min_len = old.len().min(new.len());
    let mut prefix = 0usize;
    while prefix < min_len
        && old[prefix].key == new[prefix].key
        && old[prefix].version == new[prefix].version
    {
        prefix += 1;
    }

    if prefix == old.len() && prefix == new.len() {
        return TimelinePatch::Noop;
    }

    let mut suffix = 0usize;
    while suffix < (old.len() - prefix)
        && suffix < (new.len() - prefix)
        && old[old.len() - 1 - suffix].key == new[new.len() - 1 - suffix].key
        && old[old.len() - 1 - suffix].version == new[new.len() - 1 - suffix].version
    {
        suffix += 1;
    }

    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;

    // When counts and keys match across the changed slice, prefer `Remeasure` so `ListState`
    // preserves the user's scroll anchor cleanly while streaming text or tool output.
    if old_end - prefix == new_end - prefix {
        let same_keys = (prefix..old_end).all(|i| old[i].key == new[i].key);
        if same_keys {
            return TimelinePatch::Remeasure(prefix..old_end);
        }
    }

    TimelinePatch::Splice {
        old_range: prefix..old_end,
        new_count: new_end - prefix,
    }
}

/// Returns the most recent tool row or tool group in `entries` (for `Ctrl+O`).
pub fn last_toggleable_tool_target(entries: &[TimelineEntry]) -> Option<ToolToggleTarget> {
    entries.iter().rev().find_map(|entry| match &entry.kind {
        TimelineEntryKind::Tool { cell_id, .. } => Some(ToolToggleTarget::Tool(*cell_id)),
        TimelineEntryKind::ToolGroup { first_cell_id, .. } => {
            Some(ToolToggleTarget::Group(*first_cell_id))
        }
        TimelineEntryKind::HistoryBanner { .. }
        | TimelineEntryKind::User { .. }
        | TimelineEntryKind::Assistant { .. }
        | TimelineEntryKind::Thinking { .. }
        | TimelineEntryKind::Permission { .. }
        | TimelineEntryKind::PendingQuestions { .. }
        | TimelineEntryKind::AnsweredQuestion { .. }
        | TimelineEntryKind::Notice { .. }
        | TimelineEntryKind::WarnBlock { .. }
        | TimelineEntryKind::BackgroundResult { .. }
        | TimelineEntryKind::AgentMessage { .. }
        | TimelineEntryKind::TurnEnd { .. }
        | TimelineEntryKind::Working { .. } => None,
    })
}
