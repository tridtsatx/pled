use super::*;

#[test]
fn no_scroll_while_the_pointer_is_inside_the_viewport() {
    assert_eq!(edge_scroll_velocity(300.0, 100.0, 700.0), 0.0);
    assert_eq!(edge_scroll_velocity(100.0, 100.0, 700.0), 0.0);
    assert_eq!(edge_scroll_velocity(700.0, 100.0, 700.0), 0.0);
}

#[test]
fn scrolls_toward_the_pointer_in_proportion_to_the_distance_past_the_edge() {
    let near = edge_scroll_velocity(90.0, 100.0, 700.0);
    let far = edge_scroll_velocity(40.0, 100.0, 700.0);
    assert!(
        near < 0.0 && far < near,
        "above the top scrolls up, faster when farther"
    );
    assert_eq!(far, -60.0 * GAIN_PER_PX);
    let below = edge_scroll_velocity(760.0, 100.0, 700.0);
    assert_eq!(below, 60.0 * GAIN_PER_PX);
}

#[test]
fn speed_is_clamped_on_both_ends() {
    // One pixel out would be 14 px/s: raised to the minimum.
    assert_eq!(edge_scroll_velocity(99.0, 100.0, 700.0), -MIN_SPEED);
    // A pointer a whole screen away: capped.
    assert_eq!(edge_scroll_velocity(-5_000.0, 100.0, 700.0), -MAX_SPEED);
    assert_eq!(edge_scroll_velocity(9_000.0, 100.0, 700.0), MAX_SPEED);
}

#[test]
fn frame_distance_follows_dt_and_caps_a_stalled_frame() {
    assert_eq!(frame_scroll_delta(600.0, Duration::from_millis(50)), 30.0);
    assert_eq!(
        frame_scroll_delta(600.0, Duration::from_secs(5)),
        600.0 * MAX_FRAME.as_secs_f32()
    );
    assert_eq!(frame_scroll_delta(-600.0, Duration::from_millis(50)), -30.0);
}
