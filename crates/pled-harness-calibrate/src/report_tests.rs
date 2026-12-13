use pled_harness_provider::cache_priors::CachePriors;
use pled_harness_types::CacheGranularity;

use crate::fake::{FakeCache, Shape};
use crate::scenarios::scenarios_tests::{calibrate, opts};

#[tokio::test(start_paused = true)]
async fn the_entry_states_what_was_measured_and_lists_what_was_not() {
    let (report, _) = calibrate(&FakeCache::new(Shape::Step(128)), &opts()).await;
    let entry = report.entry("fake", "model-1");
    assert_eq!(entry.source, "pled calibrate");
    assert_eq!(entry.measured_at, "2026-12-11");
    assert_eq!(
        entry.granularity,
        Some(CacheGranularity::Step { tokens: 128 })
    );
    // No TTL probes in this run: the field is unknown, not a default.
    assert_eq!(entry.ttl_secs, None);
    assert!(entry.unknown.contains(&"ttl_secs".to_string()));
    assert!(entry.notes.as_deref().unwrap().contains("granularity"));
}

#[tokio::test(start_paused = true)]
async fn the_profile_file_loads_as_priors() {
    let (report, _) = calibrate(&FakeCache::new(Shape::Exact), &opts()).await;
    let text = report.profile_toml("fake", "model-1").unwrap();
    let priors = CachePriors::parse(&text).unwrap();
    let profile = priors.profile("fake", "model-1");
    assert_eq!(profile.granularity, CacheGranularity::ExactToken);
    assert_eq!(
        profile.rewrite_tokens_per_s,
        report.calibrated.profile.rewrite_tokens_per_s
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_bottom_fill_exports_the_curve_but_no_threshold() {
    use pled_harness_provider::cache_priors::{Channel, InternalQuality};
    let mut o = opts();
    o.quality = true;
    o.quality_seeds = 1;
    let (report, _) = calibrate(&FakeCache::new(Shape::Exact), &o).await;
    let text = report.profile_toml("openai", "gpt-6.2-sol").unwrap();
    let priors = CachePriors::parse(&text).unwrap();
    let e = &priors.entries()[0];
    assert_eq!(e.quality_threshold_tokens, None);
    assert!(e.unknown.iter().any(|u| u == "quality_threshold_tokens"));
    let row = priors
        .quality("openai/gpt-6.2-sol", Channel::Subscription)
        .unwrap();
    let InternalQuality::Observed {
        points,
        window_tokens,
        ..
    } = &row.internal
    else {
        panic!("{text}")
    };
    assert_eq!(*window_tokens, 100_000);
    assert_eq!(
        points.iter().map(|p| p.fill_percent).collect::<Vec<_>>(),
        [25, 50, 75, 90]
    );
    assert!(
        points
            .iter()
            .all(|p| p.passed == 0 && p.counted == 2 && p.tokens.is_some())
    );
}

#[tokio::test(start_paused = true)]
async fn the_summary_shows_the_profile_the_samples_and_what_is_unknown() {
    let (report, _) = calibrate(&FakeCache::new(Shape::Exact), &opts()).await;
    let summary = report.summary();
    for needle in [
        "Profile",
        "granularity",
        "cut deep",
        "one char at 50%",
        "repeat: read/prefix",
        "Not measured: ",
    ] {
        assert!(summary.contains(needle), "{needle} missing in\n{summary}");
    }
}
