//! Edge autoscroll of a drag gesture: while the pointer is held past the top or bottom edge
//! of a scrolling viewport the content scrolls toward it, faster the farther it is dragged.
//! Pure math here; the host owns the (drag-scoped, never idle) frame timer.

use std::time::Duration;

/// Scroll velocity (px/s) gained per pixel the pointer is past the edge.
pub const GAIN_PER_PX: f32 = 14.0;
/// Velocity right at the edge: slow enough to aim, fast enough to visibly move.
pub const MIN_SPEED: f32 = 90.0;
/// Velocity cap, however far the pointer is dragged out.
pub const MAX_SPEED: f32 = 2_400.0;
/// Longest frame the scroll distance accounts for: a stalled frame cannot fling the view.
pub const MAX_FRAME: Duration = Duration::from_millis(100);

/// Signed scroll velocity in px/s for a pointer at `pointer_y` and a viewport spanning
/// `top..bottom`: zero inside it, negative (scroll up) above, positive (scroll down) below,
/// proportional to the distance past the edge within [`MIN_SPEED`]..=[`MAX_SPEED`].
pub fn edge_scroll_velocity(pointer_y: f32, top: f32, bottom: f32) -> f32 {
    let past = if pointer_y < top {
        pointer_y - top
    } else if pointer_y > bottom {
        pointer_y - bottom
    } else {
        return 0.0;
    };
    (past.abs() * GAIN_PER_PX)
        .clamp(MIN_SPEED, MAX_SPEED)
        .copysign(past)
}

/// Distance in px to scroll for a frame that lasted `dt` at `velocity` px/s.
pub fn frame_scroll_delta(velocity: f32, dt: Duration) -> f32 {
    velocity * dt.min(MAX_FRAME).as_secs_f32()
}

#[cfg(test)]
mod autoscroll_tests {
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
}
