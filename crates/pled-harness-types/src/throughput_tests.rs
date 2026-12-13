use super::*;

#[test]
fn tokens_per_sec_divides_tokens_by_streaming_time() {
    assert_eq!(tokens_per_sec(850, 10_000), Some(85.0));
    assert_eq!(tokens_per_sec(100, 500), Some(200.0));
}

#[test]
fn tokens_per_sec_refuses_streams_too_short_to_time() {
    // Zero duration must never divide.
    assert_eq!(tokens_per_sec(500, 0), None);
    assert_eq!(tokens_per_sec(500, MIN_STREAM_MS - 1), None);
    assert_eq!(tokens_per_sec(0, 10_000), None);
    assert_eq!(tokens_per_sec(MIN_OUTPUT_TOKENS - 1, 10_000), None);
    assert!(tokens_per_sec(MIN_OUTPUT_TOKENS, MIN_STREAM_MS).is_some());
}

#[test]
fn tally_is_time_weighted_and_skips_untimeable_requests() {
    let mut tally = ThroughputTally::default();
    assert_eq!(tally.tps(), None);
    tally.add(1000, 10_000); // 100 tok/s, long
    tally.add(100, 500); // 200 tok/s, short
    tally.add(3, 0); // a bare tool call: ignored
    assert_eq!(tally.output_tokens, 1100);
    assert_eq!(tally.stream_ms, 10_500);
    let tps = tally.tps().unwrap();
    assert!((tps - 104.76).abs() < 0.01, "{tps}");
}

#[test]
fn blend_mean_is_a_running_mean_then_an_ewma() {
    let first = blend_mean(None, 100.0).unwrap();
    assert_eq!(first, (100.0, 1));
    let second = blend_mean(Some(first), 50.0).unwrap();
    assert_eq!(second, (75.0, 2));

    // At the cap the count stops and each sample moves the mean by 1/cap.
    let capped = (80.0, MEAN_SAMPLE_CAP);
    let (mean, count) = blend_mean(Some(capped), 80.0 + f64::from(MEAN_SAMPLE_CAP)).unwrap();
    assert_eq!(count, MEAN_SAMPLE_CAP);
    assert!((mean - 81.0).abs() < 1e-9, "{mean}");
}

#[test]
fn blend_mean_ignores_bad_samples_and_restarts_from_bad_state() {
    assert_eq!(blend_mean(None, f64::NAN), None);
    assert_eq!(blend_mean(None, 0.0), None);
    assert_eq!(blend_mean(Some((60.0, 3)), f64::INFINITY), Some((60.0, 3)));
    assert_eq!(blend_mean(Some((f64::NAN, 3)), 40.0), Some((40.0, 1)));
    assert_eq!(blend_mean(Some((60.0, 0)), 40.0), Some((40.0, 1)));
}

#[test]
fn estimated_tps_counts_four_chars_per_token() {
    assert_eq!(estimated_tps(400, 1000), Some(100.0));
    assert_eq!(estimated_tps(400, 0), None);
}

#[test]
fn format_tps_rounds_and_keeps_a_decimal_under_ten() {
    assert_eq!(format_tps(85.4), "85 tok/s");
    assert_eq!(format_tps(8.46), "8.5 tok/s");
    assert_eq!(format_tps(9.96), "10 tok/s");
    assert_eq!(format_tps(120.6), "121 tok/s");
}
