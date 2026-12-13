use std::time::{Duration, Instant};

use gpui::{Pixels, ScrollDelta, TouchPhase, point, px};

use super::{WheelStep, WheelStepper};

const LINE: Pixels = px(20.0);

fn lines(y: f32) -> ScrollDelta {
    ScrollDelta::Lines(point(0.0, y))
}

fn pixels(y: f32) -> ScrollDelta {
    ScrollDelta::Pixels(point(px(0.0), px(y)))
}

fn ms(base: Instant, n: u64) -> Instant {
    base + Duration::from_millis(n)
}

#[test]
fn a_wheel_notch_is_one_step_in_its_direction() {
    let (mut w, t0) = (WheelStepper::default(), Instant::now());
    assert_eq!(
        w.feed(lines(1.0), TouchPhase::Moved, LINE, t0),
        Some(WheelStep::Next)
    );
    assert_eq!(
        w.feed(lines(-1.0), TouchPhase::Moved, LINE, ms(t0, 30)),
        Some(WheelStep::Prev)
    );
}

#[test]
fn a_big_wheel_delta_is_still_one_step() {
    let (mut w, t0) = (WheelStepper::default(), Instant::now());
    assert_eq!(
        w.feed(lines(5.0), TouchPhase::Moved, LINE, t0),
        Some(WheelStep::Next)
    );
}

#[test]
fn fractional_wheel_deltas_accumulate_to_a_line() {
    let (mut w, t0) = (WheelStepper::default(), Instant::now());
    assert_eq!(w.feed(lines(0.4), TouchPhase::Moved, LINE, t0), None);
    assert_eq!(
        w.feed(lines(0.4), TouchPhase::Moved, LINE, ms(t0, 10)),
        None
    );
    assert_eq!(
        w.feed(lines(0.4), TouchPhase::Moved, LINE, ms(t0, 20)),
        Some(WheelStep::Next)
    );
}

#[test]
fn trackpad_pixels_accumulate_and_a_flick_steps_once() {
    let (mut w, t0) = (WheelStepper::default(), Instant::now());
    assert_eq!(w.feed(pixels(8.0), TouchPhase::Started, LINE, t0), None);
    assert_eq!(
        w.feed(pixels(8.0), TouchPhase::Moved, LINE, ms(t0, 8)),
        None
    );
    assert_eq!(
        w.feed(pixels(8.0), TouchPhase::Moved, LINE, ms(t0, 16)),
        Some(WheelStep::Next)
    );
    // The rest of the flick and its inertia: nothing more.
    for i in 3..40 {
        assert_eq!(
            w.feed(pixels(30.0), TouchPhase::Moved, LINE, ms(t0, i * 8)),
            None
        );
    }
}

#[test]
fn a_new_gesture_after_a_pause_steps_again() {
    let (mut w, t0) = (WheelStepper::default(), Instant::now());
    assert!(
        w.feed(pixels(25.0), TouchPhase::Started, LINE, t0)
            .is_some()
    );
    assert_eq!(
        w.feed(pixels(25.0), TouchPhase::Moved, LINE, ms(t0, 10)),
        None
    );
    assert!(
        w.feed(pixels(25.0), TouchPhase::Moved, LINE, ms(t0, 400))
            .is_some()
    );
}

#[test]
fn the_end_of_a_gesture_and_a_reversal_both_rearm() {
    let (mut w, t0) = (WheelStepper::default(), Instant::now());
    assert!(
        w.feed(pixels(25.0), TouchPhase::Started, LINE, t0)
            .is_some()
    );
    assert_eq!(
        w.feed(pixels(0.0), TouchPhase::Ended, LINE, ms(t0, 10)),
        None
    );
    assert!(
        w.feed(pixels(25.0), TouchPhase::Moved, LINE, ms(t0, 20))
            .is_some()
    );
    assert_eq!(
        w.feed(pixels(-25.0), TouchPhase::Moved, LINE, ms(t0, 30)),
        Some(WheelStep::Prev)
    );
}

#[test]
fn horizontal_only_scroll_is_ignored() {
    let (mut w, t0) = (WheelStepper::default(), Instant::now());
    let d = ScrollDelta::Lines(point(3.0, 0.0));
    assert_eq!(w.feed(d, TouchPhase::Moved, LINE, t0), None);
}
