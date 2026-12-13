//! Window gauge geometry, stacked composition width allocation, cache breakpoint markers,
//! and chunk sorting helpers for [`super::ContextView`].

use gpui::SharedString;
use pled_harness_i18n::t;

use super::context_logic::{
    ChunkSortOrder, ContextBreakpoint, ContextChunk, ContextChunkId, ContextSegment,
    ContextSegmentKind, ContextSnapshot,
};

/// Normalized window gauge geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaugeGeometry {
    pub total_used_tokens: u64,
    pub pending_prune_tokens: u64,
    pub retained_tokens: u64,
    pub window_tokens: u64,
    pub compact_threshold_tokens: u64,
    pub retained_fraction: f32,
    pub marked_fraction: f32,
    pub compact_threshold_fraction: f32,
    pub over_threshold: bool,
}

/// Computes the effective context window size in tokens.
pub fn effective_window_tokens(snapshot: &ContextSnapshot) -> u64 {
    u64::from(
        snapshot
            .window_tokens
            .or(snapshot.usage.context_window)
            .unwrap_or(snapshot.context_config.default_context_window),
    )
}

/// Computes total used context tokens from `usage`, falling back to chunk/segment sums.
pub fn effective_used_tokens(snapshot: &ContextSnapshot) -> u64 {
    if snapshot.usage.context_tokens > 0 {
        return u64::from(snapshot.usage.context_tokens);
    }
    if !snapshot.chunks.is_empty() {
        return snapshot.chunks.iter().map(|c| c.tokens).sum();
    }
    snapshot.segments.iter().map(|s| s.tokens).sum()
}

/// Sums tokens currently pending pruning across `chunks` (or `segments` when chunks are absent).
pub fn pending_prune_tokens(chunks: &[ContextChunk], segments: &[ContextSegment]) -> u64 {
    if !chunks.is_empty() {
        chunks
            .iter()
            .filter(|c| c.is_pending_prune())
            .map(|c| c.tokens)
            .sum()
    } else {
        segments
            .iter()
            .map(|s| s.marked_prune_tokens.min(s.tokens))
            .sum()
    }
}

/// Collects IDs of chunks currently pending pruning.
pub fn pending_prune_chunk_ids(chunks: &[ContextChunk]) -> Vec<ContextChunkId> {
    chunks
        .iter()
        .filter(|c| c.is_pending_prune())
        .map(|c| c.id.clone())
        .collect()
}

/// Updates the `kept_by_user` override on one chunk by `id`, returning `true` if changed.
pub fn set_chunk_keep(chunks: &mut [ContextChunk], id: &ContextChunkId, keep: bool) -> bool {
    let Some(chunk) = chunks.iter_mut().find(|c| &c.id == id) else {
        return false;
    };
    let Some(mark) = chunk.prune_mark.as_mut() else {
        return false;
    };
    if mark.kept_by_user == keep {
        return false;
    }
    mark.kept_by_user = keep;
    true
}

/// Updates `kept_by_user` on every marked chunk, returning `true` if any changed.
pub fn set_all_chunks_keep(chunks: &mut [ContextChunk], keep: bool) -> bool {
    let mut changed = false;
    for chunk in chunks {
        if let Some(mark) = chunk.prune_mark.as_mut()
            && mark.kept_by_user != keep
        {
            mark.kept_by_user = keep;
            changed = true;
        }
    }
    changed
}

/// Resolves segments for the composition bar:
/// 1. Explicit `snapshot.segments`,
/// 2. Else derived from `snapshot.chunks` in conversation order,
/// 3. Else a single fallback segment derived from `UsageTotals` (`is_fallback = true`).
pub fn effective_segments(snapshot: &ContextSnapshot) -> (Vec<ContextSegment>, bool) {
    if !snapshot.segments.is_empty() {
        return (snapshot.segments.clone(), false);
    }
    if !snapshot.chunks.is_empty() {
        let mut ordered = snapshot.chunks.clone();
        ordered.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        let segs = ordered
            .into_iter()
            .map(|c| {
                let pending_prune = c.is_pending_prune();
                let mut seg = ContextSegment::new(c.id.0.clone(), c.kind, c.label, c.tokens);
                if c.cached {
                    seg.cached_tokens = c.tokens;
                }
                if pending_prune {
                    seg.marked_prune_tokens = c.tokens;
                }
                seg
            })
            .collect();
        return (segs, false);
    }

    let used = effective_used_tokens(snapshot);
    if used == 0 {
        return (Vec::new(), true);
    }
    let cached_tokens = snapshot
        .usage
        .cache_hit_percent()
        .map(|pct| {
            let ratio = (f64::from(pct) / 100.0).clamp(0.0, 1.0);
            ((used as f64) * ratio).round() as u64
        })
        .unwrap_or(0)
        .min(used);

    (
        vec![
            ContextSegment::new(
                "usage-fallback",
                ContextSegmentKind::History,
                t!("settings-context-legend-active"),
                used,
            )
            .cached_tokens(cached_tokens),
        ],
        true,
    )
}

/// Computes normalized fractions for the window gauge bar and auto-compact marker.
pub fn compute_gauge_geometry(
    used_tokens: u64,
    pending_prune: u64,
    window_tokens: u64,
    compaction_threshold: f32,
) -> GaugeGeometry {
    let clamped_threshold = if compaction_threshold.is_finite() {
        compaction_threshold.clamp(0.0, 1.0)
    } else {
        0.85
    };
    let compact_threshold_tokens =
        ((window_tokens as f64) * f64::from(clamped_threshold)).round() as u64;
    let effective_pending = pending_prune.min(used_tokens);
    let retained_tokens = used_tokens.saturating_sub(effective_pending);

    if window_tokens == 0 {
        return GaugeGeometry {
            total_used_tokens: used_tokens,
            pending_prune_tokens: effective_pending,
            retained_tokens,
            window_tokens,
            compact_threshold_tokens: 0,
            retained_fraction: 0.0,
            marked_fraction: 0.0,
            compact_threshold_fraction: clamped_threshold,
            over_threshold: false,
        };
    }

    let win = window_tokens as f64;
    let total_frac = ((used_tokens as f64) / win).clamp(0.0, 1.0) as f32;
    let retained_fraction = ((retained_tokens as f64) / win).clamp(0.0, 1.0) as f32;
    let marked_fraction = (total_frac - retained_fraction).max(0.0);
    let over_threshold = used_tokens >= compact_threshold_tokens && compact_threshold_tokens > 0;

    GaugeGeometry {
        total_used_tokens: used_tokens,
        pending_prune_tokens: effective_pending,
        retained_tokens,
        window_tokens,
        compact_threshold_tokens,
        retained_fraction,
        marked_fraction,
        compact_threshold_fraction: clamped_threshold,
        over_threshold,
    }
}

/// Computed pixel & fractional geometry for one segment in the stacked bar.
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentLayout {
    pub id: SharedString,
    pub kind: ContextSegmentKind,
    pub label: SharedString,
    pub tokens: u64,
    pub width_px: f32,
    pub width_fraction: f32,
    pub start_fraction: f32,
    pub cached_fraction: f32,
    pub marked_fraction: f32,
}

/// Splits `total_width_px` among `weights` (all above zero), each at least `min_width_px`
/// and the rest in proportion, after `gap_px` between neighbours. Empty when there is
/// nothing to split or no width left for it. When even the minimums do not fit, the width
/// is shared evenly.
pub fn allocate_widths(
    weights: &[u64],
    total_width_px: f32,
    gap_px: f32,
    min_width_px: f32,
) -> Vec<f32> {
    let count = weights.len();
    if count == 0 || total_width_px <= 0.0 {
        return Vec::new();
    }

    let gap = gap_px.max(0.0);
    let total_gaps = gap * (count.saturating_sub(1) as f32);
    let available = (total_width_px - total_gaps).max(0.0);
    if available <= 0.0 {
        return Vec::new();
    }

    let mut widths = vec![0.0_f32; count];
    if (count as f32) * min_width_px >= available {
        let even = available / (count as f32);
        widths.fill(even);
        return widths;
    }
    let mut locked = vec![false; count];
    let mut remaining_px = available;

    loop {
        let unlocked_weight: f64 = weights
            .iter()
            .enumerate()
            .filter(|(i, _)| !locked[*i])
            .map(|(_, w)| *w as f64)
            .sum();
        if unlocked_weight <= 0.0 {
            break;
        }
        let mut newly_locked = false;
        for (i, weight) in weights.iter().enumerate() {
            if locked[i] {
                continue;
            }
            let share = (remaining_px as f64) * ((*weight as f64) / unlocked_weight);
            if (share as f32) < min_width_px {
                widths[i] = min_width_px;
                locked[i] = true;
                remaining_px = (remaining_px - min_width_px).max(0.0);
                newly_locked = true;
            }
        }
        if !newly_locked {
            for (i, weight) in weights.iter().enumerate() {
                if !locked[i] {
                    widths[i] =
                        ((remaining_px as f64) * ((*weight as f64) / unlocked_weight)) as f32;
                }
            }
            break;
        }
    }
    widths
}

/// Allocates segment widths across `total_width_px`, enforcing `min_width_px` per visible
/// segment without exceeding the available width after `gap_px` spacing.
pub fn compute_segment_layouts(
    segments: &[ContextSegment],
    total_width_px: f32,
    gap_px: f32,
    min_width_px: f32,
) -> Vec<SegmentLayout> {
    let visible: Vec<&ContextSegment> = segments.iter().filter(|s| s.tokens > 0).collect();
    let weights: Vec<u64> = visible.iter().map(|s| s.tokens).collect();
    let widths = allocate_widths(&weights, total_width_px, gap_px, min_width_px);
    if widths.is_empty() {
        return Vec::new();
    }
    let gap = gap_px.max(0.0);

    let mut cursor_px = 0.0_f32;
    visible
        .into_iter()
        .zip(widths)
        .map(|(seg, width_px)| {
            let start_fraction = (cursor_px / total_width_px).clamp(0.0, 1.0);
            let width_fraction = (width_px / total_width_px).clamp(0.0, 1.0);
            cursor_px += width_px + gap;
            let cached_fraction =
                (seg.cached_tokens as f64 / seg.tokens as f64).clamp(0.0, 1.0) as f32;
            let marked_fraction =
                (seg.marked_prune_tokens as f64 / seg.tokens as f64).clamp(0.0, 1.0) as f32;
            SegmentLayout {
                id: seg.id.clone(),
                kind: seg.kind,
                label: seg.label.clone(),
                tokens: seg.tokens,
                width_px,
                width_fraction,
                start_fraction,
                cached_fraction,
                marked_fraction,
            }
        })
        .collect()
}

/// Positioned cache breakpoint marker along the composition bar.
#[derive(Clone, Debug, PartialEq)]
pub struct BreakpointMarker {
    pub id: SharedString,
    pub label: SharedString,
    pub note: Option<SharedString>,
    pub at_tokens: u64,
    pub position_fraction: f32,
    pub is_latest: bool,
}

/// Computes normalized horizontal marker positions (`0.0..=1.0`) sorted by `at_tokens`.
pub fn compute_breakpoint_markers(
    breakpoints: &[ContextBreakpoint],
    total_tokens: u64,
) -> Vec<BreakpointMarker> {
    if breakpoints.is_empty() || total_tokens == 0 {
        return Vec::new();
    }
    let mut sorted: Vec<&ContextBreakpoint> = breakpoints.iter().collect();
    sorted.sort_by_key(|bp| bp.at_tokens);
    let last_ix = sorted.len() - 1;
    sorted
        .into_iter()
        .enumerate()
        .map(|(ix, bp)| BreakpointMarker {
            id: bp.id.clone(),
            label: bp.label.clone(),
            note: bp.note.clone(),
            at_tokens: bp.at_tokens,
            position_fraction: (bp.at_tokens as f64 / total_tokens as f64).clamp(0.0, 1.0) as f32,
            is_latest: ix == last_ix,
        })
        .collect()
}

/// Rows of marker labels above the bar. A label that fits in none is left out; its line stays.
pub const MARKER_LABEL_ROWS: usize = 2;
/// Space kept between two labels in one row.
const MARKER_LABEL_GAP_PX: f32 = 8.0;

/// A marker label to place: where its marker sits (`0.0..=1.0` of the bar), its width, and
/// whether it goes first (the latest request is never the one left out).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkerLabel {
    pub position_fraction: f32,
    pub width_px: f32,
    pub priority: bool,
}

/// Where each label goes: `(left px, row)`, or `None` when it fits in no row. A label centers on
/// its marker and stays inside `bar_w`; labels in one row never overlap. Priority labels are
/// placed first, the rest in marker order.
pub fn layout_marker_labels(labels: &[MarkerLabel], bar_w: f32) -> Vec<Option<(f32, usize)>> {
    let mut rows: [Vec<(f32, f32)>; MARKER_LABEL_ROWS] = Default::default();
    let mut out = vec![None; labels.len()];
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by_key(|&ix| !labels[ix].priority);
    for ix in order {
        let label = labels[ix];
        let left = (label.position_fraction * bar_w - label.width_px / 2.0)
            .clamp(0.0, (bar_w - label.width_px).max(0.0));
        let right = left + label.width_px;
        let free = |row: &Vec<(f32, f32)>| {
            row.iter()
                .all(|&(l, r)| right + MARKER_LABEL_GAP_PX <= l || left >= r + MARKER_LABEL_GAP_PX)
        };
        if let Some(row) = rows.iter().position(free) {
            rows[row].push((left, right));
            out[ix] = Some((left, row));
        }
    }
    out
}

/// Sorts context chunks according to `order` without mutating the source slice.
pub fn sort_chunks(chunks: &[ContextChunk], order: ChunkSortOrder) -> Vec<ContextChunk> {
    let mut out = chunks.to_vec();
    match order {
        ChunkSortOrder::Conversation => {
            out.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        }
        ChunkSortOrder::SizeDesc => {
            out.sort_by(|a, b| {
                b.tokens
                    .cmp(&a.tokens)
                    .then_with(|| a.order.cmp(&b.order))
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
        ChunkSortOrder::MarkedFirst => {
            out.sort_by(|a, b| {
                mark_priority(a)
                    .cmp(&mark_priority(b))
                    .then_with(|| b.tokens.cmp(&a.tokens))
                    .then_with(|| a.order.cmp(&b.order))
            });
        }
    }
    out
}

fn mark_priority(chunk: &ContextChunk) -> u8 {
    if chunk.is_pending_prune() {
        0
    } else if chunk.has_prune_mark() {
        1
    } else {
        2
    }
}

/// Formats a token count concisely (`300`, `9.4K`, `182K`, `1M`).
pub fn format_tokens_short(tokens: u64) -> String {
    crate::format::format_tokens_compact(tokens)
}
