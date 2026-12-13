use super::*;

#[test]
fn refreshes_when_missing_or_stale_only() {
    let mut clock = RateLimitClock::default();
    let t0 = Instant::now();
    assert!(clock.should_refresh("opencode-go", t0), "nothing yet");
    clock.note_received("opencode-go", t0);
    assert!(!clock.should_refresh("opencode-go", t0 + Duration::from_secs(60)));
    assert!(clock.should_refresh("opencode-go", t0 + RATE_LIMIT_STALE_AFTER));
}

#[test]
fn one_ask_per_stale_span_even_without_an_answer() {
    let mut clock = RateLimitClock::default();
    let t0 = Instant::now();
    assert!(clock.take_refresh("openai", t0));
    assert!(!clock.take_refresh("openai", t0 + Duration::from_secs(10)));
    assert!(clock.take_refresh("openai", t0 + RATE_LIMIT_STALE_AFTER));
}

#[test]
fn maps_stay_bounded() {
    let mut clock = RateLimitClock::default();
    let t0 = Instant::now();
    for i in 0..(crate::state::MAX_TRANSPORT_RATE_LIMIT_PROVIDERS + 4) {
        clock.note_received(&format!("p{i}"), t0 + Duration::from_millis(i as u64));
    }
    assert_eq!(
        clock.received.len(),
        crate::state::MAX_TRANSPORT_RATE_LIMIT_PROVIDERS
    );
    assert!(clock.should_refresh("p0", t0), "the oldest was dropped");
}
