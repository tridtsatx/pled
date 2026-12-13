use super::*;

#[test]
fn thumb_geometry_hidden_when_content_fits_or_empty() {
    assert_eq!(compute_thumb_geometry(200.0, 200.0, 0.0, 0.0, 20.0), None);
    assert_eq!(compute_thumb_geometry(200.0, 200.0, 0.3, 0.0, 20.0), None);
    assert_eq!(compute_thumb_geometry(0.0, 200.0, 300.0, 0.0, 20.0), None);
}

#[test]
fn thumb_geometry_positions_at_top_middle_and_bottom() {
    // viewport = 200, max_scroll = 800 => content = 1000, ratio = 0.2 => thumb_len = 40
    let top = compute_thumb_geometry(200.0, 200.0, 800.0, 0.0, 20.0).unwrap();
    assert!((top.thumb_len - 40.0).abs() < 0.01);
    assert!(top.thumb_start.abs() < 0.01);

    let mid = compute_thumb_geometry(200.0, 200.0, 800.0, -400.0, 20.0).unwrap();
    assert!((mid.thumb_start - 80.0).abs() < 0.01);

    let bottom = compute_thumb_geometry(200.0, 200.0, 800.0, -800.0, 20.0).unwrap();
    assert!((bottom.thumb_start - 160.0).abs() < 0.01);
}

#[test]
fn thumb_geometry_respects_minimum_thumb_length() {
    let geom = compute_thumb_geometry(100.0, 100.0, 10_000.0, -5_000.0, 24.0).unwrap();
    assert!((geom.thumb_len - 24.0).abs() < 0.01);
    assert!((geom.thumb_start - 38.0).abs() < 0.01);
}

#[test]
fn pointer_drag_maps_linearly_and_clamps_to_bounds() {
    // track_origin = 50, track_len = 200, thumb_len = 40 => travel = 160, max_scroll = 800
    assert_eq!(
        compute_scroll_offset_from_pointer(10.0, 50.0, 200.0, 40.0, 10.0, 800.0),
        0.0
    );
    let mid = compute_scroll_offset_from_pointer(140.0, 50.0, 200.0, 40.0, 10.0, 800.0);
    // thumb_start = 140 - 50 - 10 = 80 => half of travel 160 => 400
    assert!((mid - 400.0).abs() < 0.01);

    let end = compute_scroll_offset_from_pointer(400.0, 50.0, 200.0, 40.0, 10.0, 800.0);
    assert!((end - 800.0).abs() < 0.01);
}
