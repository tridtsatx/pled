//! Maps the daemon's `ContextBreakdown` onto the context view's [`ContextSnapshot`].

use std::collections::HashSet;

use gpui::SharedString;
use pled_harness_i18n::t;
use pled_harness_types::{ContextBreakdown, ContextKind};

use crate::views::{
    ContextBreakpoint, ContextChunk, ContextChunkId, ContextSegmentKind, ContextSnapshot, PruneMark,
};

fn segment_kind(kind: ContextKind) -> ContextSegmentKind {
    match kind {
        ContextKind::System => ContextSegmentKind::System,
        ContextKind::Tools => ContextSegmentKind::Tools,
        ContextKind::Files | ContextKind::Memory => ContextSegmentKind::Files,
        ContextKind::Summary => ContextSegmentKind::Summary,
        ContextKind::User => ContextSegmentKind::User,
        ContextKind::Assistant => ContextSegmentKind::Assistant,
        ContextKind::Tool => ContextSegmentKind::ToolOutputs,
        ContextKind::Agent => ContextSegmentKind::Agent,
    }
}

/// Fills `base` (usage, window, labels) with the breakdown's items, cache breakpoints and
/// prune marks. `kept` holds the item ids the user protected from pruning.
pub(crate) fn apply_breakdown(
    mut base: ContextSnapshot,
    breakdown: &ContextBreakdown,
    kept: &HashSet<String>,
) -> ContextSnapshot {
    // The last breakpoint is where the provider's cache is estimated to end: items
    // that lie wholly before it are cached.
    let cached_until = breakdown
        .breakpoints
        .last()
        .map_or(0, |bp| u64::from(bp.at_tokens));
    let mut end = 0u64;
    let mut first_marked_start: Option<u64> = None;
    base.chunks = breakdown
        .items
        .iter()
        .enumerate()
        .map(|(order, item)| {
            let start = end;
            end += u64::from(item.tokens);
            if item.mark.is_some() && first_marked_start.is_none() {
                first_marked_start = Some(start);
            }
            ContextChunk {
                id: ContextChunkId::new(item.id.clone()),
                order,
                kind: segment_kind(item.kind),
                label: SharedString::from(item.label.clone()),
                note: item.note.clone().map(SharedString::from),
                tokens: u64::from(item.tokens),
                cached: end <= cached_until,
                prune_mark: item.mark.clone().map(|reason| PruneMark {
                    reason: SharedString::from(reason),
                    kept_by_user: kept.contains(&item.id),
                }),
            }
        })
        .collect();
    base.breakpoints = breakdown
        .breakpoints
        .iter()
        .enumerate()
        .map(|(i, bp)| ContextBreakpoint {
            id: SharedString::from(format!("bp-{i}")),
            label: SharedString::from(bp.label.clone()),
            note: bp.note.clone().map(SharedString::from),
            at_tokens: u64::from(bp.at_tokens),
        })
        .collect();
    // Dropping an item restarts the cache from it: what was cached after it is paid again.
    base.cache_rewrite_estimate_tokens =
        first_marked_start.map(|start| cached_until.saturating_sub(start));
    base.pruned_earlier_note = (breakdown.pruned_items > 0).then(|| {
        SharedString::from(t!(
            "shell-context-pruned-earlier",
            count = breakdown.pruned_items
        ))
    });
    base
}

#[cfg(test)]
#[path = "context_snapshot_tests.rs"]
mod context_snapshot_tests;
