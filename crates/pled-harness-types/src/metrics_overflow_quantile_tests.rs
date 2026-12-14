use super::{HISTOGRAM_BUCKETS, LatencyHist};

/// A quantile that lands in the overflow bucket must report the observed
/// maximum. It used to report `u64::MAX`, which is not a duration — it
/// showed up in `pled stats` as `p99=18446744073709551615us` on a real
/// 128-subagent run, where p99 genuinely exceeded the top bucket.
#[test]
fn a_quantile_past_the_last_bucket_reports_the_observed_max() {
    let hist = LatencyHist::new();
    // Comfortably above the last real bound (2^23 µs ≈ 8.4s).
    let huge = 20_000_000u64;
    hist.record(huge);
    let snapshot = hist.snapshot();

    assert_eq!(
        snapshot.quantile_micros(0.99),
        huge,
        "p99 in the overflow bucket must be the max, not u64::MAX"
    );
    assert!(
        snapshot.quantile_micros(0.99) < u64::MAX,
        "a duration anyone can read"
    );
}

/// The fix must not move a quantile that fits in a real bucket.
#[test]
fn a_quantile_inside_a_real_bucket_is_unaffected() {
    let hist = LatencyHist::new();
    for _ in 0..100 {
        hist.record(64);
    }
    let snapshot = hist.snapshot();
    assert_eq!(snapshot.quantile_micros(0.50), 128);
    assert_eq!(snapshot.quantile_micros(0.99), 128);
}

#[test]
fn the_last_bucket_index_is_the_overflow_one() {
    // Pins where a huge value lands and that the recorded duration survives
    // the trip — the assumption the quantile fix rests on.
    let huge = u64::MAX / 2;
    let hist = LatencyHist::new();
    hist.record(huge);
    assert_eq!(LatencyHist::bucket_of(huge), HISTOGRAM_BUCKETS - 1);
    assert_eq!(hist.snapshot().max_micros, huge);
}
