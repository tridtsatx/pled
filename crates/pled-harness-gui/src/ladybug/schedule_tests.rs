use std::time::Duration;

use super::{MIN_GAP_MS, WALK, due, pose, random, rolled};
use crate::ladybug::outline::Outline;

#[test]
fn a_walk_fades_in_and_out_on_the_border_and_covers_one_and_a_half_laps() {
    let outline = Outline::new(200.0, 60.0, 10.0);
    let start = pose(&outline, Duration::ZERO).expect("walking");
    assert_eq!(start.alpha, 0.0);
    let mid = pose(&outline, WALK / 2).expect("walking");
    assert_eq!(mid.alpha, 1.0);
    // Half way through 1.5 laps is 0.75 of a lap from the start.
    let want = outline.at(outline.length() * 0.75);
    assert!((mid.spot.x - want.x).abs() < 1e-2 && (mid.spot.y - want.y).abs() < 1e-2);
    let last = pose(&outline, WALK - Duration::from_millis(1)).expect("walking");
    assert!(last.alpha < 0.01);
    assert_eq!(pose(&outline, WALK), None, "gone when the walk is over");
}

#[test]
fn legs_alternate_between_two_poses() {
    let outline = Outline::new(200.0, 60.0, 10.0);
    let at = |ms| {
        pose(&outline, Duration::from_millis(ms))
            .expect("walking")
            .second_gait
    };
    assert_ne!(at(10), at(80));
    assert_eq!(at(10), at(150));
}

#[test]
fn a_walk_is_due_only_when_enabled_and_three_days_passed() {
    let now = 10 * MIN_GAP_MS;
    assert!(due(true, None, now));
    assert!(!due(false, None, now));
    assert!(!due(true, Some(now - MIN_GAP_MS + 1), now));
    assert!(due(true, Some(now - MIN_GAP_MS), now));
    assert!(
        !due(true, Some(now + 5), now),
        "a clock that went back is too soon"
    );
}

#[test]
fn the_roll_is_one_in_ten() {
    assert_eq!((0..100u64).filter(|n| rolled(*n)).count(), 10);
    // The seed really varies between calls.
    assert!(
        (0..8)
            .map(|_| random())
            .collect::<std::collections::HashSet<_>>()
            .len()
            > 1
    );
}
