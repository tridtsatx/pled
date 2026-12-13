//! Turns wheel / trackpad scroll events over a footer chip into discrete steps.
//!
//! A step needs one line's worth of scroll in one direction; a notch of a mouse wheel is exactly
//! that, trackpad pixels accumulate until they reach it. At most one step comes out of an event.
//! A trackpad flick (and its inertia) is one gesture: it steps once, then stays quiet until the
//! gesture ends, pauses, or turns around — otherwise a single flick would run across every level.

use std::time::{Duration, Instant};

use gpui::{Pixels, ScrollDelta, TouchPhase, px};

/// A pause this long between two pixel events ends the gesture.
const GESTURE_GAP: Duration = Duration::from_millis(120);

/// Direction of one step: wheel up (content moves down) is `Next`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelStep {
    Next,
    Prev,
}

impl WheelStep {
    /// `+1` for [`WheelStep::Next`], `-1` for [`WheelStep::Prev`].
    pub fn sign(self) -> i32 {
        match self {
            WheelStep::Next => 1,
            WheelStep::Prev => -1,
        }
    }
}

#[derive(Debug, Default)]
pub struct WheelStepper {
    /// Pixels gathered towards the next step (signed, wheel-up positive).
    acc: f32,
    /// A pixel gesture already produced its step.
    spent: bool,
    /// Sign of the last event's delta, to tell a reversal from a continuation.
    last_dir: f32,
    last_event: Option<Instant>,
}

impl WheelStepper {
    /// Feeds one scroll event; `line` is the pixel size of one step.
    pub fn feed(
        &mut self,
        delta: ScrollDelta,
        phase: TouchPhase,
        line: Pixels,
        now: Instant,
    ) -> Option<WheelStep> {
        let line = f32::from(line).max(1.0);
        let dy = f32::from(delta.pixel_delta(px(line)).y);
        let gesture_over = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        if dy == 0.0 {
            if gesture_over {
                *self = Self::default();
            }
            return None;
        }
        let pixel_gesture = matches!(delta, ScrollDelta::Pixels(_));
        let gap = self
            .last_event
            .is_some_and(|t| now.saturating_duration_since(t) > GESTURE_GAP);
        self.last_event = Some(now);
        if matches!(phase, TouchPhase::Started) || gap {
            self.acc = 0.0;
            self.spent = false;
        }
        if self.last_dir != 0.0 && self.last_dir != dy.signum() {
            // Turned around: a new gesture the other way.
            self.acc = 0.0;
            self.spent = false;
        }
        self.last_dir = dy.signum();
        let step = if pixel_gesture && self.spent {
            None
        } else {
            self.acc += dy;
            (self.acc.abs() >= line).then(|| {
                let step = if self.acc > 0.0 {
                    WheelStep::Next
                } else {
                    WheelStep::Prev
                };
                self.acc = 0.0;
                self.spent = pixel_gesture;
                step
            })
        };
        if gesture_over {
            *self = Self::default();
        }
        step
    }
}

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod wheel_tests;
