use std::time::Duration;

use super::*;

fn sid(id: &str) -> SessionId {
    SessionId::from(id.to_string())
}

#[test]
fn live_estimate_then_real_figures() {
    let mut meter = ThroughputMeter::default();
    let s = sid("ses_a");
    meter.bind(Some(&s));
    let t0 = Instant::now();
    meter.turn_started();
    meter.note_delta(200, t0);
    meter.note_delta(200, t0 + Duration::from_millis(500));
    // 400 chars ≈ 100 tokens over one second.
    let live = meter.display_tps(Some(&s), true, t0 + Duration::from_secs(1));
    assert_eq!(live, Some(100.0));

    meter.request_finished(850, 10_000);
    assert_eq!(meter.live_tps(t0 + Duration::from_secs(2)), None);
    assert_eq!(meter.turn_tps(), Some(85.0));
    // Between requests of a running turn: the session average.
    assert_eq!(meter.display_tps(Some(&s), true, t0), Some(85.0));
    assert_eq!(meter.display_tps(Some(&s), false, t0), Some(85.0));
}

#[test]
fn a_new_turn_resets_the_turn_but_not_the_session() {
    let mut meter = ThroughputMeter::default();
    meter.bind(Some(&sid("ses_a")));
    meter.request_finished(1000, 10_000);
    meter.turn_started();
    assert_eq!(meter.turn_tps(), None);
    assert_eq!(meter.session_tps(), Some(100.0));
}

#[test]
fn another_session_starts_from_zero() {
    let mut meter = ThroughputMeter::default();
    let a = sid("ses_a");
    let b = sid("ses_b");
    meter.bind(Some(&a));
    meter.request_finished(1000, 10_000);
    assert_eq!(meter.display_tps(Some(&b), false, Instant::now()), None);
    meter.bind(Some(&b));
    assert_eq!(meter.session_tps(), None);
}

#[test]
fn the_live_estimate_waits_for_a_timeable_stretch() {
    let mut meter = ThroughputMeter::default();
    let t0 = Instant::now();
    meter.note_delta(4000, t0);
    assert_eq!(meter.live_tps(t0), None, "zero elapsed never divides");
}
