use pled_harness_types::Effort;

use super::*;

#[test]
fn headers_are_capped_at_thirty_seconds_whatever_the_idle_budget() {
    let waits = StreamWaits::new(180, Effort::Medium).unwrap();
    assert_eq!(waits.idle_secs, 180);
    assert_eq!(waits.headers_secs, 30);
    assert_eq!(waits.first_byte_secs, 60);
}

#[test]
fn first_byte_scales_with_effort_but_never_exceeds_the_idle_budget() {
    let high = StreamWaits::new(180, Effort::High).unwrap();
    assert_eq!(
        (high.idle_secs, high.headers_secs, high.first_byte_secs),
        (360, 30, 120)
    );
    let max = StreamWaits::new(180, Effort::Max).unwrap();
    assert_eq!((max.idle_secs, max.first_byte_secs), (720, 240));
    let short = StreamWaits::new(1, Effort::Max).unwrap();
    assert_eq!(
        (short.idle_secs, short.headers_secs, short.first_byte_secs),
        (4, 4, 4)
    );
}

#[test]
fn zero_idle_disables_every_bound() {
    assert_eq!(StreamWaits::new(0, Effort::Max), None);
}
