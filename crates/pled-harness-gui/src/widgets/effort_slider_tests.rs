use super::*;

#[test]
fn level_fraction_spans_zero_to_one_cleanly() {
    assert_eq!(level_fraction(0, 0), 0.0);
    assert_eq!(level_fraction(0, 1), 0.0);
    assert_eq!(level_fraction(0, 5), 0.0);
    assert!((level_fraction(1, 5) - 0.25).abs() < 0.001);
    assert!((level_fraction(2, 5) - 0.50).abs() < 0.001);
    assert!((level_fraction(4, 5) - 1.0).abs() < 0.001);
    assert!((level_fraction(99, 5) - 1.0).abs() < 0.001);
}

#[test]
fn snap_slider_index_snaps_nearest_notch_and_clamps() {
    // 5 levels (indices 0..=4) across track [20..220] (width = 200) => step every 50 px.
    assert_eq!(snap_slider_index(0.0, 20.0, 200.0, 5), 0);
    assert_eq!(snap_slider_index(20.0, 20.0, 200.0, 5), 0);
    assert_eq!(snap_slider_index(44.0, 20.0, 200.0, 5), 0);
    assert_eq!(snap_slider_index(46.0, 20.0, 200.0, 5), 1);
    assert_eq!(snap_slider_index(120.0, 20.0, 200.0, 5), 2);
    assert_eq!(snap_slider_index(196.0, 20.0, 200.0, 5), 4);
    assert_eq!(snap_slider_index(400.0, 20.0, 200.0, 5), 4);
}

#[test]
fn snap_slider_handles_degenerate_tracks_and_single_level() {
    assert_eq!(snap_slider_index(100.0, 20.0, 0.0, 5), 0);
    assert_eq!(snap_slider_index(100.0, 20.0, 200.0, 1), 0);
    assert_eq!(snap_slider_index(100.0, 20.0, 200.0, 0), 0);
    assert_eq!(fraction_from_x(100.0, 20.0, -5.0), 0.0);
}
