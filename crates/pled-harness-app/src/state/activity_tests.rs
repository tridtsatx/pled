use super::*;

#[test]
fn the_duration_text_is_whole_seconds_then_minutes() {
    assert_eq!(format_activity_secs(0), "0s");
    assert_eq!(format_activity_secs(9), "9s");
    assert_eq!(format_activity_secs(59), "59s");
    assert_eq!(format_activity_secs(60), "1m00s");
    assert_eq!(format_activity_secs(125), "2m05s");
}

#[test]
fn only_long_or_failed_background_jobs_earn_a_transcript_line() {
    use crate::state::{BackgroundOutcome, background_worth_reporting};

    assert!(!background_worth_reporting(BackgroundOutcome::Completed, 0));
    assert!(!background_worth_reporting(
        BackgroundOutcome::Completed,
        29_999
    ));
    assert!(background_worth_reporting(
        BackgroundOutcome::Completed,
        30_000
    ));
    // A job that failed is reported however briefly it ran.
    assert!(background_worth_reporting(BackgroundOutcome::Failed, 5));
    assert!(background_worth_reporting(BackgroundOutcome::Killed, 5));
}

#[test]
fn the_thinking_line_reads_the_whole_turn_not_the_phase() {
    use crate::state::ClientState;
    use pled_harness_types::Config;
    use std::time::{Duration, Instant};

    let mut state: ClientState = ClientState::new(Config::default(), "0.0.0".into());
    let now = Instant::now();
    state.turn_active = true;
    state.turn_started_at = Some(now - Duration::from_millis(14_400));
    // The thinking phase starts now: its own age is zero, the turn's is 14 s.
    assert_eq!(state.tick_phase(now).map(|(p, _)| p), Some(Phase::Thinking));
    assert_eq!(state.phase_elapsed_ms, 0);
    assert_eq!(state.turn_elapsed_ms, 14_400);
    // Turn start unknown: the phase's age stands in.
    state.turn_started_at = None;
    state.tick_phase(now + Duration::from_millis(2_000));
    assert_eq!(state.turn_elapsed_ms, 2_000);
}

/// The rail's clock for the main agent reads the turn's start at draw time: between
/// two ticks it keeps counting instead of showing the value of the last event.
#[test]
fn the_turn_clock_follows_the_draw_time_not_the_last_tick() {
    use crate::state::ClientState;
    use pled_harness_types::Config;
    use std::time::{Duration, Instant};

    let mut state: ClientState = ClientState::new(Config::default(), "0.0.0".into());
    let now = Instant::now();
    assert_eq!(state.turn_elapsed_at(now), None, "idle: no clock");
    state.turn_active = true;
    state.turn_started_at = Some(now);
    state.tick_phase(now);
    assert_eq!(state.turn_elapsed_ms, 0);
    assert_eq!(
        state.turn_elapsed_at(now + Duration::from_millis(3_000)),
        Some(3_000)
    );
    // No start instant: the last tick's value.
    state.turn_started_at = None;
    assert_eq!(
        state.turn_elapsed_at(now + Duration::from_millis(3_000)),
        Some(0)
    );
}
