//! Minimal `gpui::ListState` diff computation and tool toggle targeting over [`TimelineEntry`].

use std::collections::HashMap;
use std::ops::Range;

use super::model::{TimelineEntry, TimelineEntryKind, TimelineKey};

/// One atomic operation inside [`TimelinePatch::Batch`], ordered tail-to-head so earlier
/// operations never invalidate the indices of later ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineOp {
    Remeasure(Range<usize>),
    Splice {
        old_range: Range<usize>,
        new_count: usize,
    },
}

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
    /// Multiple non-overlapping operations ordered from highest index to lowest so each op's
    /// indices remain valid against the list state after earlier ops run.
    Batch(Vec<TimelineOp>),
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
    let old_mid = &old[prefix..old_end];
    let new_mid = &new[prefix..new_end];

    // When counts and keys match across the changed slice, prefer `Remeasure` so `ListState`
    // preserves the user's scroll anchor cleanly while streaming text or tool output.
    if old_mid.len() == new_mid.len()
        && old_mid
            .iter()
            .zip(new_mid.iter())
            .all(|(a, b)| a.key == b.key)
    {
        return TimelinePatch::Remeasure(prefix..old_end);
    }

    if old_mid.is_empty() || new_mid.is_empty() {
        return TimelinePatch::Splice {
            old_range: prefix..old_end,
            new_count: new_mid.len(),
        };
    }

    // Dual-ended or split edits (e.g. HistoryBanner flip + tail stream, or head eviction + tail
    // append): keep the longest ordered run of surviving `TimelineKey` anchors and emit disjoint
    // ops ordered tail-to-head so indices remain valid as each op runs.
    let anchors = find_key_anchors(old_mid, new_mid);
    if anchors.is_empty() {
        return TimelinePatch::Splice {
            old_range: prefix..old_end,
            new_count: new_mid.len(),
        };
    }

    let mut ops: Vec<TimelineOp> = Vec::new();
    let mut old_pos = 0usize;
    let mut new_pos = 0usize;
    for (oi, nj) in anchors {
        if old_pos < oi || new_pos < nj {
            ops.push(TimelineOp::Splice {
                old_range: (prefix + old_pos)..(prefix + oi),
                new_count: nj - new_pos,
            });
        }
        if old_mid[oi].version != new_mid[nj].version {
            let abs_old = prefix + oi;
            match ops.last_mut() {
                Some(TimelineOp::Remeasure(range)) if range.end == abs_old => {
                    range.end = abs_old + 1;
                }
                _ => ops.push(TimelineOp::Remeasure(abs_old..abs_old + 1)),
            }
        }
        old_pos = oi + 1;
        new_pos = nj + 1;
    }
    if old_pos < old_mid.len() || new_pos < new_mid.len() {
        ops.push(TimelineOp::Splice {
            old_range: (prefix + old_pos)..old_end,
            new_count: new_mid.len() - new_pos,
        });
    }

    match ops.len() {
        0 => TimelinePatch::Noop,
        1 => match ops.pop() {
            Some(TimelineOp::Remeasure(range)) => TimelinePatch::Remeasure(range),
            Some(TimelineOp::Splice {
                old_range,
                new_count,
            }) => TimelinePatch::Splice {
                old_range,
                new_count,
            },
            None => TimelinePatch::Noop,
        },
        _ => {
            ops.reverse();
            TimelinePatch::Batch(ops)
        }
    }
}

/// Returns the longest strictly increasing chain of uniquely matched `(old_ix, new_ix)` key pairs.
fn find_key_anchors(old: &[TimelineEntry], new: &[TimelineEntry]) -> Vec<(usize, usize)> {
    let mut old_unique: HashMap<&TimelineKey, Option<usize>> = HashMap::with_capacity(old.len());
    for (oi, entry) in old.iter().enumerate() {
        old_unique
            .entry(&entry.key)
            .and_modify(|slot| *slot = None)
            .or_insert(Some(oi));
    }

    let mut new_unique: HashMap<&TimelineKey, Option<usize>> = HashMap::with_capacity(new.len());
    for (nj, entry) in new.iter().enumerate() {
        new_unique
            .entry(&entry.key)
            .and_modify(|slot| *slot = None)
            .or_insert(Some(nj));
    }

    let mut matches: Vec<(usize, usize)> = Vec::new();
    for (oi, entry) in old.iter().enumerate() {
        if old_unique.get(&entry.key) == Some(&Some(oi))
            && let Some(Some(nj)) = new_unique.get(&entry.key)
        {
            matches.push((oi, *nj));
        }
    }
    if matches.is_empty() {
        return Vec::new();
    }

    let mut tails: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; matches.len()];
    for (mi, &(_, nj)) in matches.iter().enumerate() {
        let pos = tails.partition_point(|&tail_mi| matches[tail_mi].1 < nj);
        if pos > 0 {
            prev[mi] = Some(tails[pos - 1]);
        }
        if pos == tails.len() {
            tails.push(mi);
        } else {
            tails[pos] = mi;
        }
    }

    let mut chain = Vec::with_capacity(tails.len());
    let mut cur = tails.last().copied();
    while let Some(mi) = cur {
        chain.push(matches[mi]);
        cur = prev[mi];
    }
    chain.reverse();
    chain
}

/// Anchor identity captured before a `Splice` / `Batch` mutates `ListState`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScrollAnchorKey {
    /// Top of list was `HistoryBanner`; anchor to the first item after it so prepending older
    /// history does not jump backward to index 0.
    AfterBanner(TimelineKey),
    /// Anchor to the item currently at the top of the viewport.
    Item(TimelineKey),
}

/// Captures the scroll anchor for `top_ix` in `entries`.
pub fn capture_anchor(entries: &[TimelineEntry], top_ix: usize) -> Option<ScrollAnchorKey> {
    if top_ix >= entries.len() {
        return None;
    }
    if top_ix == 0 && entries[0].key == TimelineKey::HistoryBanner && entries.len() > 1 {
        return Some(ScrollAnchorKey::AfterBanner(entries[1].key.clone()));
    }
    Some(ScrollAnchorKey::Item(entries[top_ix].key.clone()))
}

/// Resolves the target index of `anchor` in `new_entries`. For [`ScrollAnchorKey::AfterBanner`],
/// returns `None` unless older items were actually prepended ahead of the anchored row.
pub fn resolve_anchor(anchor: &ScrollAnchorKey, new_entries: &[TimelineEntry]) -> Option<usize> {
    match anchor {
        ScrollAnchorKey::AfterBanner(key) => {
            let new_ix = new_entries.iter().position(|e| &e.key == key)?;
            let prepended = new_ix > 1
                || (new_ix == 1
                    && new_entries
                        .first()
                        .is_some_and(|e| e.key != TimelineKey::HistoryBanner));
            prepended.then_some(new_ix)
        }
        ScrollAnchorKey::Item(key) => new_entries.iter().position(|e| &e.key == key),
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

#[cfg(test)]
#[path = "diff_tests.rs"]
mod diff_tests;
