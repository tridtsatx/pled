use super::*;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(x), px(y)),
        size: Size {
            width: px(w),
            height: px(h),
        },
    }
}

fn sz(w: f32, h: f32) -> Size<Pixels> {
    Size {
        width: px(w),
        height: px(h),
    }
}

#[test]
fn places_below_and_start_aligned_when_space_allows() {
    let placed = compute_popover_placement(
        rect(100.0, 50.0, 120.0, 28.0),
        sz(200.0, 160.0),
        sz(1000.0, 700.0),
        PopoverPlacementConfig::default(),
    );

    assert_eq!(placed.side, PopoverSide::Bottom);
    assert_eq!(placed.align, PopoverAlign::Start);
    assert_eq!(placed.origin, point(px(100.0), px(82.0)));
}

#[test]
fn flips_above_when_bottom_overflows_and_top_fits() {
    let placed = compute_popover_placement(
        rect(100.0, 580.0, 120.0, 28.0),
        sz(200.0, 160.0),
        sz(1000.0, 700.0),
        PopoverPlacementConfig::default(),
    );

    assert_eq!(placed.side, PopoverSide::Top);
    assert_eq!(placed.align, PopoverAlign::Start);
    assert_eq!(placed.origin, point(px(100.0), px(416.0)));
}

#[test]
fn flips_top_preferred_to_bottom_when_near_top_edge() {
    let cfg = PopoverPlacementConfig {
        preferred_side: PopoverSide::Top,
        ..Default::default()
    };
    let placed = compute_popover_placement(
        rect(100.0, 30.0, 120.0, 28.0),
        sz(200.0, 160.0),
        sz(1000.0, 700.0),
        cfg,
    );

    assert_eq!(placed.side, PopoverSide::Bottom);
    assert_eq!(placed.origin, point(px(100.0), px(62.0)));
}

#[test]
fn flips_start_to_end_when_right_edge_overflows() {
    let placed = compute_popover_placement(
        rect(880.0, 100.0, 90.0, 28.0),
        sz(220.0, 150.0),
        sz(1000.0, 700.0),
        PopoverPlacementConfig::default(),
    );

    assert_eq!(placed.align, PopoverAlign::End);
    assert_eq!(placed.origin, point(px(750.0), px(132.0)));
}

#[test]
fn flips_end_preferred_to_start_when_left_edge_overflows() {
    let cfg = PopoverPlacementConfig {
        preferred_align: PopoverAlign::End,
        ..Default::default()
    };
    let placed = compute_popover_placement(
        rect(20.0, 100.0, 60.0, 28.0),
        sz(220.0, 150.0),
        sz(1000.0, 700.0),
        cfg,
    );

    assert_eq!(placed.align, PopoverAlign::Start);
    assert_eq!(placed.origin, point(px(20.0), px(132.0)));
}

#[test]
fn clamps_inside_margin_when_neither_side_fits_completely() {
    let placed = compute_popover_placement(
        rect(5.0, 140.0, 40.0, 28.0),
        sz(300.0, 400.0),
        sz(320.0, 300.0),
        PopoverPlacementConfig::default(),
    );

    assert_eq!(placed.origin, point(px(8.0), px(8.0)));
}

#[test]
fn places_inside_a_frame_that_does_not_start_at_the_window_origin() {
    // A panel at x = 400 of a 1400 px window: the popover flips and clamps against the panel.
    let frame = rect(400.0, 0.0, 500.0, 700.0);
    let anchor = rect(820.0, 100.0, 60.0, 28.0);
    let placed = place_in_frame(
        anchor,
        sz(220.0, 150.0),
        frame,
        PopoverPlacementConfig::default(),
    );

    // It would hang out of the panel's right edge (900), so it right-aligns to the anchor.
    assert_eq!(placed.align, PopoverAlign::End);
    assert_eq!(placed.origin, point(px(660.0), px(132.0)));
    assert!(placed.origin.x >= frame.origin.x);
}

#[test]
fn a_whole_window_frame_places_like_the_plain_viewport() {
    let anchor = rect(100.0, 50.0, 120.0, 28.0);
    let config = PopoverPlacementConfig::default();
    let plain = compute_popover_placement(anchor, sz(200.0, 160.0), sz(1000.0, 700.0), config);
    let framed = place_in_frame(
        anchor,
        sz(200.0, 160.0),
        rect(0.0, 0.0, 1000.0, 700.0),
        config,
    );
    assert_eq!(plain, framed);
}
