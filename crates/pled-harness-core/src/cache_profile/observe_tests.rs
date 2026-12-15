use std::time::Duration;

use tokio::time::Instant;

use pled_harness_types::cache_evidence::CacheObservation;
use pled_harness_types::{ModelRoute, Usage};

use super::Tracker;

fn route(model: &str) -> ModelRoute {
    ModelRoute::new("p", model)
}

fn usage(input: u64, read: u64) -> Usage {
    Usage {
        input_tokens: input,
        cache_read_tokens: read,
        ..Usage::default()
    }
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// A first response at `t0` (nothing to compare), ended 10 s later.
fn primed(tracker: &Tracker, t0: Instant) {
    assert_eq!(
        tracker.finish(&route("m"), &usage(20_000, 0), 0, t0, t0 + secs(10)),
        None
    );
}

#[test]
fn measurements_bound_the_prefix_by_route_generation_and_cut() {
    let tracker = Tracker::default();
    primed(&tracker, Instant::now());
    assert_eq!(tracker.available_prefix(&route("m"), 0), 20_000);
    tracker.note_cut(15_000);
    assert_eq!(tracker.available_prefix(&route("m"), 0), 15_000);
    assert_eq!(tracker.available_prefix(&route("other"), 0), 0);
    assert_eq!(tracker.available_prefix(&route("m"), 1), 0);
}

#[test]
fn the_next_response_is_compared_with_the_prompt_the_previous_one_left_cached() {
    let (tracker, t0) = (Tracker::default(), Instant::now());
    primed(&tracker, t0);
    let obs = tracker.finish(
        &route("m"),
        &usage(20_600, 20_000),
        0,
        t0 + secs(15),
        t0 + secs(20),
    );
    assert_eq!(
        obs,
        Some(CacheObservation::Append {
            gap_secs: 5,
            expected_tokens: 20_000,
            read_tokens: 20_000,
        })
    );
}

#[test]
fn a_keep_warm_ping_restarts_the_gap() {
    let (tracker, t0) = (Tracker::default(), Instant::now());
    primed(&tracker, t0);
    let at = t0 + secs(250);
    let read = usage(21_000, 20_000);
    assert!(!tracker.touch(&route("other"), 0, at, &read));
    assert!(!tracker.touch(&route("m"), 1, at, &read));
    assert!(!tracker.touch(&route("m"), 0, at, &usage(21_000, 9_999)));
    assert!(tracker.gap_secs(&route("other"), 0).is_none());
    assert!(tracker.gap_secs(&route("m"), 1).is_none());
    assert_eq!(
        tracker.warm_prefix(&route("m"), 0).unwrap().0,
        t0 + secs(10)
    );
    assert!(tracker.touch(&route("m"), 0, at, &read));
    let obs = tracker.finish(
        &route("m"),
        &usage(21_000, 20_000),
        0,
        t0 + secs(300),
        t0 + secs(305),
    );
    assert!(matches!(
        obs,
        Some(CacheObservation::Append { gap_secs: 50, .. })
    ));
}

#[test]
fn a_compaction_between_responses_is_not_an_append_but_the_next_one_is() {
    let (tracker, t0) = (Tracker::default(), Instant::now());
    primed(&tracker, t0);
    // Generation 1: the history was rewritten.
    assert_eq!(
        tracker.finish(
            &route("m"),
            &usage(5_000, 1_000),
            1,
            t0 + secs(30),
            t0 + secs(40)
        ),
        None
    );
    let obs = tracker.finish(
        &route("m"),
        &usage(5_400, 5_000),
        1,
        t0 + secs(45),
        t0 + secs(50),
    );
    assert_eq!(
        obs,
        Some(CacheObservation::Append {
            gap_secs: 5,
            expected_tokens: 5_000,
            read_tokens: 5_000,
        })
    );
}

#[test]
fn a_reported_cut_is_observed_once_as_a_cut() {
    let (tracker, t0) = (Tracker::default(), Instant::now());
    primed(&tracker, t0);
    tracker.note_cut(12_000);
    assert!(tracker.warm_prefix(&route("m"), 0).is_none());
    let obs = tracker.finish(
        &route("m"),
        &usage(15_000, 11_904),
        0,
        t0 + secs(15),
        t0 + secs(20),
    );
    assert_eq!(
        obs,
        Some(CacheObservation::Cut {
            gap_secs: 5,
            kept_tokens: 12_000,
            read_tokens: 11_904,
        })
    );
    let next = tracker.finish(
        &route("m"),
        &usage(15_500, 15_000),
        0,
        t0 + secs(22),
        t0 + secs(25),
    );
    assert!(matches!(next, Some(CacheObservation::Append { .. })));
}

/// The freehand step that marks results and compacts: the cut's kept prefix belongs to a
/// history the compaction replaced, so the response is neither a cut nor an append.
#[test]
fn a_cut_followed_by_a_compaction_is_not_observed_as_a_cut() {
    let (tracker, t0) = (Tracker::default(), Instant::now());
    primed(&tracker, t0);
    tracker.note_cut(80_000);
    let obs = tracker.finish(
        &route("m"),
        &usage(5_000, 0),
        1,
        t0 + secs(15),
        t0 + secs(20),
    );
    assert_eq!(obs, None);
    let next = tracker.finish(
        &route("m"),
        &usage(5_400, 5_000),
        1,
        t0 + secs(22),
        t0 + secs(25),
    );
    assert!(matches!(next, Some(CacheObservation::Append { .. })));
}

/// An early cut and a later one before the same request: the provider can reuse only
/// what the earliest kept. The later cut must not raise the bar the response is held to.
#[test]
fn several_cuts_before_one_response_are_observed_at_the_earliest() {
    let (tracker, t0) = (Tracker::default(), Instant::now());
    primed(&tracker, t0);
    tracker.note_cut(8_000);
    tracker.note_cut(15_000);
    assert_eq!(tracker.available_prefix(&route("m"), 0), 8_000);
    let obs = tracker.finish(
        &route("m"),
        &usage(15_000, 7_936),
        0,
        t0 + secs(15),
        t0 + secs(20),
    );
    assert_eq!(
        obs,
        Some(CacheObservation::Cut {
            gap_secs: 5,
            kept_tokens: 8_000,
            read_tokens: 7_936,
        })
    );
}

#[test]
fn another_route_or_a_missing_prompt_size_starts_over() {
    let (tracker, t0) = (Tracker::default(), Instant::now());
    primed(&tracker, t0);
    assert_eq!(
        tracker.finish(
            &route("other"),
            &usage(20_000, 0),
            0,
            t0 + secs(11),
            t0 + secs(12)
        ),
        None
    );
    // No usage: the baseline is dropped, so the next response compares with nothing.
    assert_eq!(
        tracker.finish(
            &route("other"),
            &usage(0, 0),
            0,
            t0 + secs(13),
            t0 + secs(14)
        ),
        None
    );
    assert_eq!(
        tracker.finish(
            &route("other"),
            &usage(20_000, 0),
            0,
            t0 + secs(15),
            t0 + secs(16)
        ),
        None
    );
}
