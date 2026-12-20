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
#[path = "autoscroll_tests.rs"]
mod autoscroll_tests;
