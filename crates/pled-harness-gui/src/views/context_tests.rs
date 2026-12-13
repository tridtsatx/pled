use pled_harness_types::{ContextConfig, UsageTotals};

use super::context_logic::{
    ChunkSortOrder, ContextBreakpoint, ContextChunk, ContextChunkId, ContextSegment,
    ContextSegmentKind, ContextSnapshot, PruneMark,
};
use super::context_math::{
    compute_breakpoint_markers, compute_gauge_geometry, compute_segment_layouts,
    effective_segments, effective_used_tokens, effective_window_tokens, format_tokens_short,
    pending_prune_chunk_ids, pending_prune_tokens, set_all_chunks_keep, set_chunk_keep,
    sort_chunks,
};

fn approx_eq(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-3, "expected {a} ≈ {b}");
}

fn sample_chunk(id: &str, order: usize, kind: ContextSegmentKind, tokens: u64) -> ContextChunk {
    ContextChunk {
        id: ContextChunkId::from(id),
        order,
        kind,
        label: id.to_owned().into(),
        note: None,
        tokens,
        cached: false,
        prune_mark: None,
    }
}

#[test]
fn gauge_geometry_handles_normal_threshold_and_zero_window() {
    let g = compute_gauge_geometry(182_000, 18_400, 1_000_000, 0.85);
    assert_eq!(g.retained_tokens, 163_600);
    assert_eq!(g.compact_threshold_tokens, 850_000);
    approx_eq(g.retained_fraction, 0.1636);
    approx_eq(g.marked_fraction, 0.0184);
    approx_eq(g.compact_threshold_fraction, 0.85);
    assert!(!g.over_threshold);

    let over = compute_gauge_geometry(900_000, 0, 1_000_000, 0.85);
    assert!(over.over_threshold);
    approx_eq(over.retained_fraction, 0.9);

    let clamped = compute_gauge_geometry(1_500_000, 200_000, 1_000_000, 0.85);
    assert!(clamped.retained_fraction + clamped.marked_fraction <= 1.0001);

    let zero_win = compute_gauge_geometry(1_000, 100, 0, 0.85);
    assert_eq!(zero_win.retained_fraction, 0.0);
    assert_eq!(zero_win.marked_fraction, 0.0);
    assert!(!zero_win.over_threshold);
}

#[test]
fn segment_layouts_enforce_min_width_and_preserve_total_width() {
    let segs = vec![
        ContextSegment::new("sys", ContextSegmentKind::System, "System", 9_400)
            .cached_tokens(9_400),
        ContextSegment::new("tiny", ContextSegmentKind::User, "Turn 1", 100),
        ContextSegment::new("tools", ContextSegmentKind::ToolOutputs, "Outputs", 90_500)
            .cached_tokens(45_250)
            .marked_prune_tokens(22_625),
        ContextSegment::new("zero", ContextSegmentKind::Agent, "Empty", 0),
    ];

    let layouts = compute_segment_layouts(&segs, 1000.0, 2.0, 4.0);
    assert_eq!(layouts.len(), 3, "zero-token segments must be skipped");
    assert_eq!(layouts[1].id.as_ref(), "tiny");
    assert!(layouts[1].width_px >= 4.0);

    // 3 visible segments -> 2 gaps of 2.0 px -> available = 996.0 px.
    let total_w: f32 = layouts.iter().map(|l| l.width_px).sum();
    approx_eq(total_w, 996.0);
    approx_eq(layouts[0].cached_fraction, 1.0);
    approx_eq(layouts[2].cached_fraction, 0.5);
    approx_eq(layouts[2].marked_fraction, 0.25);

    // Very narrow width where count * min_width >= available divides evenly.
    let narrow = compute_segment_layouts(&segs, 10.0, 1.0, 5.0);
    assert_eq!(narrow.len(), 3);
    let narrow_total: f32 = narrow.iter().map(|l| l.width_px).sum();
    approx_eq(narrow_total, 8.0);
}

#[test]
fn breakpoint_markers_sort_and_normalize_positions() {
    let bps = vec![
        ContextBreakpoint {
            id: "bp2".into(),
            label: "Cache breakpoint 2".into(),
            note: None,
            at_tokens: 150_000,
        },
        ContextBreakpoint {
            id: "bp1".into(),
            label: "Cache breakpoint 1".into(),
            note: Some("42K".into()),
            at_tokens: 50_000,
        },
    ];
    let markers = compute_breakpoint_markers(&bps, 200_000);
    assert_eq!(markers.len(), 2);
    assert_eq!(markers[0].id.as_ref(), "bp1");
    assert!(!markers[0].is_latest);
    approx_eq(markers[0].position_fraction, 0.25);
    assert_eq!(markers[1].id.as_ref(), "bp2");
    assert!(markers[1].is_latest);
    approx_eq(markers[1].position_fraction, 0.75);
}

#[test]
fn usage_only_snapshot_renders_sensible_fallback_segments() {
    let usage = UsageTotals {
        input: 100_000,
        cache_read: 75_000,
        context_tokens: 40_000,
        context_window: Some(200_000),
        ..UsageTotals::default()
    };
    let snap = ContextSnapshot::from_usage(
        "main agent",
        "opus-5.5",
        usage,
        None,
        ContextConfig::default(),
        0.85,
    );

    assert_eq!(effective_window_tokens(&snap), 200_000);
    assert_eq!(effective_used_tokens(&snap), 40_000);
    let (segs, is_fallback) = effective_segments(&snap);
    assert!(is_fallback);
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].tokens, 40_000);
    assert_eq!(segs[0].cached_tokens, 30_000);

    let empty = ContextSnapshot::from_usage(
        "main agent",
        "opus-5.5",
        UsageTotals::default(),
        None,
        ContextConfig::default(),
        0.85,
    );
    assert_eq!(
        effective_window_tokens(&empty),
        ContextConfig::default().default_context_window as u64
    );
    let (empty_segs, _) = effective_segments(&empty);
    assert!(empty_segs.is_empty());
}

#[test]
fn chunk_sorting_and_keep_toggling_update_pending_prune_totals() {
    let mut c1 = sample_chunk("c1", 0, ContextSegmentKind::System, 9_000);
    c1.cached = true;

    let mut c2 = sample_chunk("c2", 1, ContextSegmentKind::ToolOutputs, 12_000);
    c2.prune_mark = Some(PruneMark {
        reason: "Superseded search".into(),
        kept_by_user: false,
    });

    let mut c3 = sample_chunk("c3", 2, ContextSegmentKind::ToolOutputs, 25_000);
    c3.prune_mark = Some(PruneMark {
        reason: "Stale file read".into(),
        kept_by_user: true,
    });

    let mut c4 = sample_chunk("c4", 3, ContextSegmentKind::Assistant, 18_000);
    c4.prune_mark = Some(PruneMark {
        reason: "Verbose log".into(),
        kept_by_user: false,
    });

    let mut chunks = vec![c3.clone(), c1.clone(), c4.clone(), c2.clone()];

    let by_order = sort_chunks(&chunks, ChunkSortOrder::Conversation);
    assert_eq!(
        by_order.iter().map(|c| c.id.0.as_ref()).collect::<Vec<_>>(),
        vec!["c1", "c2", "c3", "c4"]
    );

    let by_size = sort_chunks(&chunks, ChunkSortOrder::SizeDesc);
    assert_eq!(
        by_size.iter().map(|c| c.id.0.as_ref()).collect::<Vec<_>>(),
        vec!["c3", "c4", "c2", "c1"]
    );

    let marked_first = sort_chunks(&chunks, ChunkSortOrder::MarkedFirst);
    assert_eq!(
        marked_first
            .iter()
            .map(|c| c.id.0.as_ref())
            .collect::<Vec<_>>(),
        vec!["c4", "c2", "c3", "c1"]
    );

    assert_eq!(pending_prune_tokens(&chunks, &[]), 30_000);
    assert_eq!(
        pending_prune_chunk_ids(&chunks),
        vec![ContextChunkId::from("c4"), ContextChunkId::from("c2")]
    );

    assert!(set_chunk_keep(
        &mut chunks,
        &ContextChunkId::from("c2"),
        true
    ));
    assert!(!set_chunk_keep(
        &mut chunks,
        &ContextChunkId::from("c2"),
        true
    ));
    assert_eq!(pending_prune_tokens(&chunks, &[]), 18_000);

    assert!(set_all_chunks_keep(&mut chunks, true));
    assert_eq!(pending_prune_tokens(&chunks, &[]), 0);

    assert!(set_all_chunks_keep(&mut chunks, false));
    assert_eq!(pending_prune_tokens(&chunks, &[]), 55_000);
}

#[test]
fn token_formatting_handles_small_thousands_and_millions() {
    assert_eq!(format_tokens_short(300), "300");
    assert_eq!(format_tokens_short(9_400), "9.4K");
    assert_eq!(format_tokens_short(24_000), "24K");
    assert_eq!(format_tokens_short(182_000), "182K");
    assert_eq!(format_tokens_short(1_000_000), "1M");
    assert_eq!(format_tokens_short(1_500_000), "1.5M");
}

#[test]
fn close_marker_labels_go_to_a_second_row_instead_of_overlapping() {
    use super::context_math::{MarkerLabel, layout_marker_labels};
    let label = |position_fraction, priority| MarkerLabel {
        position_fraction,
        width_px: 120.0,
        priority,
    };
    // "Static prefix" and "Last request" a few hundred tokens apart near the right end.
    let placed = layout_marker_labels(&[label(0.88, false), label(0.97, true)], 1000.0);
    let (a, b) = (placed[0].unwrap(), placed[1].unwrap());
    assert_ne!(a.1, b.1, "{placed:?}");
    assert!(b.0 + 120.0 <= 1000.0, "kept inside the bar: {placed:?}");

    // Far apart: one row.
    let placed = layout_marker_labels(&[label(0.1, false), label(0.9, true)], 1000.0);
    assert_eq!(placed[0].unwrap().1, 0);
    assert_eq!(placed[1].unwrap().1, 0);

    // Three on top of each other: the latest is kept, one is left out.
    let placed = layout_marker_labels(
        &[label(0.95, false), label(0.96, false), label(0.97, true)],
        1000.0,
    );
    assert!(placed[2].is_some());
    assert_eq!(placed.iter().filter(|p| p.is_none()).count(), 1);
}
