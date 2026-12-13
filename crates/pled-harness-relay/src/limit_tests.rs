use std::time::{Duration, Instant};

use super::TokenBucket;

#[test]
fn burst_then_refill() {
    let t0 = Instant::now();
    let mut b = TokenBucket::new(10, 3, t0);
    assert!(b.take(1, t0) && b.take(1, t0) && b.take(1, t0));
    assert!(!b.take(1, t0), "burst spent");
    assert!(
        b.take(1, t0 + Duration::from_millis(100)),
        "0.1 s refills one token"
    );
    assert!(!b.take(1, t0 + Duration::from_millis(100)));
}

#[test]
fn refill_is_capped_at_burst() {
    let t0 = Instant::now();
    let mut b = TokenBucket::new(1000, 2, t0);
    let later = t0 + Duration::from_secs(60);
    assert!(b.take(2, later));
    assert!(!b.take(1, later));
}

#[test]
fn oversized_take_is_refused_without_spending() {
    let t0 = Instant::now();
    let mut b = TokenBucket::new(1, 5, t0);
    assert!(!b.take(6, t0));
    assert!(b.take(5, t0));
}
