use super::*;

#[test]
fn buckets_are_log2_microseconds() {
    assert_eq!(LatencyHist::bucket_of(1), 0);
    assert_eq!(LatencyHist::bucket_of(2), 1);
    assert_eq!(LatencyHist::bucket_of(3), 1);
    assert_eq!(LatencyHist::bucket_of(4), 2);
    assert_eq!(LatencyHist::bucket_of(1_000), 9);
    assert_eq!(
        LatencyHist::bucket_of(0),
        0,
        "zero clamps into the first bucket"
    );
}

#[test]
fn a_huge_observation_lands_in_the_overflow_bucket() {
    assert_eq!(
        LatencyHist::bucket_of(u64::MAX),
        HISTOGRAM_BUCKETS - 1,
        "an absurd duration must not index out of bounds"
    );
    let hist = LatencyHist::new();
    hist.record(u64::MAX);
    assert_eq!(hist.snapshot().buckets[HISTOGRAM_BUCKETS - 1], 1);
}

#[test]
fn count_mean_and_max_track_the_observations() {
    let hist = LatencyHist::new();
    hist.record(10);
    hist.record(20);
    hist.record(30);
    let snap = hist.snapshot();
    assert_eq!(snap.count, 3);
    assert_eq!(snap.total_micros, 60);
    assert_eq!(snap.mean_micros(), 20);
    assert_eq!(snap.max_micros, 30);
}

#[test]
fn quantiles_walk_the_buckets_in_order() {
    let hist = LatencyHist::new();
    for _ in 0..90 {
        hist.record(1); // bucket 0
    }
    for _ in 0..10 {
        hist.record(1_000_000); // bucket 19
    }
    let snap = hist.snapshot();
    assert_eq!(snap.quantile_micros(0.5), bucket_upper_micros(0));
    assert_eq!(snap.quantile_micros(0.95), bucket_upper_micros(19));
    assert_eq!(snap.quantile_micros(1.0), bucket_upper_micros(19));
}

#[test]
fn an_empty_histogram_reports_zero_rather_than_garbage() {
    let snap = LatencyHist::new().snapshot();
    assert_eq!(snap.count, 0);
    assert_eq!(snap.mean_micros(), 0);
    assert_eq!(snap.quantile_micros(0.99), 0);
}

#[test]
fn durations_convert_to_microseconds() {
    let hist = LatencyHist::new();
    hist.record_duration(std::time::Duration::from_micros(1_500));
    assert_eq!(hist.snapshot().count, 1);
    assert_eq!(hist.snapshot().total_micros, 1_500);
}
