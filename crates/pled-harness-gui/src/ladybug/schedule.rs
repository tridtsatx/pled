//! When the ladybug walks, and where it is at a given moment of the walk.

use std::hash::BuildHasher as _;
use std::time::Duration;

use super::outline::{Outline, Spot};

/// How long one walk lasts, from appearing to being gone.
pub const WALK: Duration = Duration::from_secs(8);
/// Laps of the border in one walk.
const LAPS: f32 = 1.5;
/// The bug fades in and out over this long at either end, on the border.
const FADE: Duration = Duration::from_millis(600);
/// A leg pose lasts this long before the other tripod takes over.
const STEP: Duration = Duration::from_millis(70);

/// At most one walk per this long (three days, in milliseconds).
const MIN_GAP_MS: u64 = 3 * 24 * 60 * 60 * 1000;
/// A turn end starts a walk one time in this many.
const CHANCE: u64 = 10;

/// Where the bug is and how it looks `elapsed` into a walk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub spot: Spot,
    /// `0.0..=1.0`: fully drawn in the middle of the walk.
    pub alpha: f32,
    /// Which of the two leg poses to draw.
    pub second_gait: bool,
}

/// The pose `elapsed` into a walk along `outline`; `None` once the walk is over.
pub fn pose(outline: &Outline, elapsed: Duration) -> Option<Pose> {
    if elapsed >= WALK {
        return None;
    }
    let progress = elapsed.as_secs_f32() / WALK.as_secs_f32();
    let edge = elapsed.min(WALK - elapsed).as_secs_f32() / FADE.as_secs_f32();
    let t = edge.clamp(0.0, 1.0);
    Some(Pose {
        spot: outline.at(outline.length() * LAPS * progress),
        alpha: t * t * (3.0 - 2.0 * t),
        second_gait: (elapsed.as_millis() / STEP.as_millis()) % 2 == 1,
    })
}

/// Whether a turn end may start a walk: the switch is on and the last walk was long enough
/// ago (a clock that went back counts as too soon).
pub fn due(enabled: bool, last_shown_ms: Option<u64>, now_ms: u64) -> bool {
    enabled && last_shown_ms.is_none_or(|last| now_ms.saturating_sub(last) >= MIN_GAP_MS)
}

/// The one-in-ten roll of a turn end (`roll` is any uniformly random number).
pub fn rolled(roll: u64) -> bool {
    roll.is_multiple_of(CHANCE)
}

/// A random number from the standard library's per-instance random hasher seed.
pub fn random() -> u64 {
    std::hash::RandomState::new().hash_one(0u8)
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod schedule_tests;
