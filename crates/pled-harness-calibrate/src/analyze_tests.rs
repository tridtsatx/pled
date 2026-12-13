use pled_harness_types::{CacheGranularity, MidEditLoss};

use super::*;
use crate::measure::{CacheRun, Hit, MinProbe};

fn cut(label: &str, kept: u64, read: u64) -> CutSample {
    CutSample {
        label: label.into(),
        kept,
        read,
        input: kept + 1000,
    }
}

fn kind(cuts: &[CutSample], points: &[u64]) -> CacheGranularity {
    granularity(cuts, points).unwrap().0
}

#[test]
fn exact_when_every_cut_reads_to_its_position() {
    let cuts = [
        cut("a", 10_000, 10_000),
        cut("b", 30_000, 29_990),
        cut("c", 50_000, 50_000),
    ];
    assert_eq!(kind(&cuts, &[]), CacheGranularity::ExactToken);
}

#[test]
fn a_step_is_the_next_size_above_the_worst_shortfall() {
    let cuts = [
        cut("a", 10_000, 9_984),
        cut("b", 30_000, 29_952),
        cut("c", 50_000, 49_920),
    ];
    assert_eq!(kind(&cuts, &[]), CacheGranularity::Step { tokens: 128 });
}

#[test]
fn a_cut_that_reads_nothing_rules_out_a_step() {
    let cuts = [
        cut("a", 10_000, 0),
        cut("b", 30_000, 29_952),
        cut("c", 50_000, 49_920),
    ];
    // 29_952 is a point the dialog was sent up to: breakpoints, not a step.
    assert!(matches!(
        kind(&cuts, &[100, 29_952, 49_920]),
        CacheGranularity::Breakpoints { .. }
    ));
    assert_eq!(kind(&cuts, &[100]), CacheGranularity::BestEffort);
}

#[test]
fn too_few_cuts_say_nothing() {
    assert!(granularity(&[cut("a", 10_000, 10_000)], &[]).is_none());
}

#[test]
fn a_read_beyond_the_cut_is_not_exact() {
    let cuts = [
        cut("a", 10_000, 12_000),
        cut("b", 30_000, 30_000),
        cut("c", 50_000, 50_000),
    ];
    assert_eq!(kind(&cuts, &[]), CacheGranularity::BestEffort);
}

fn latency(speed: f64, sizes: &[u64]) -> Vec<LatencyPoint> {
    sizes
        .iter()
        .map(|&uncached| LatencyPoint {
            uncached,
            ttft_ms: 300 + (uncached as f64 / speed * 1000.0) as u64,
        })
        .collect()
}

#[test]
fn prefill_speed_is_the_slope_of_first_token_time() {
    let tps = prefill_speed(&latency(23_000.0, &[2_000, 8_000, 24_000, 64_000])).unwrap();
    assert!((22_000..=24_000).contains(&tps), "{tps}");
}

#[test]
fn prefill_speed_needs_spread_and_a_rising_line() {
    assert_eq!(
        prefill_speed(&latency(23_000.0, &[2_000, 3_000, 4_000])),
        None
    );
    let flat = [2_000u64, 10_000, 30_000].map(|u| LatencyPoint {
        uncached: u,
        ttft_ms: 500,
    });
    assert_eq!(prefill_speed(&flat), None);
}

#[test]
fn calibrated_share_matches_live_reads_across_the_ttl_threshold() {
    use pled_harness_types::cache_evidence::{CacheEvidence, CacheObservation, MIN_P_SAMPLES};

    for (reads, expected) in [
        ([49_000; 3], 0.49),
        ([51_000; 3], 0.51),
        ([100_000, 0, 100_000], 2.0 / 3.0),
        ([150_000, 0, 50_000], 0.5),
    ] {
        let [first, second, third] = reads.map(|read| Hit {
            expected: 100_000,
            read,
        });
        let prior = calibrate(&Measurements {
            cache: Some(CacheRun {
                repeats: vec![first, second],
                appends: vec![third],
                ..Default::default()
            }),
            ..Default::default()
        })
        .profile;
        assert!((prior.p_hit - expected).abs() < 1e-6, "{reads:?}");
        let mut live = CacheEvidence::default();
        for n in 1..=MIN_P_SAMPLES {
            live.fold(
                CacheObservation::Append {
                    gap_secs: 5,
                    expected_tokens: 100_000,
                    read_tokens: 75_000,
                },
                1024,
            );
            let mut profile = prior.clone();
            live.apply(&mut profile);
            let want = if n < MIN_P_SAMPLES { expected } else { 0.75 };
            assert!((profile.p_hit - want).abs() < 1e-6, "{reads:?}, n={n}");
        }
    }
    assert_eq!(
        ttl_bracket(&[probe(180, 5100), probe(360, 4900)]),
        (Some(180), Some(360))
    );
}

fn probe(gap: u32, read: u64) -> TtlProbe {
    TtlProbe {
        gap_secs: gap,
        hit: Hit {
            expected: 10_000,
            read,
        },
    }
}

#[test]
fn the_bracket_is_the_last_hit_before_the_first_miss() {
    let probes = [
        probe(960, 0),
        probe(180, 10_000),
        probe(360, 10_000),
        probe(2400, 0),
    ];
    assert_eq!(ttl_bracket(&probes), (Some(360), Some(960)));
    assert_eq!(ttl_bracket(&[probe(180, 10_000)]), (Some(180), None));
    assert_eq!(ttl_bracket(&[probe(180, 0)]), (None, Some(180)));
}

#[test]
fn a_hit_after_a_miss_is_reported_not_trusted() {
    let m = Measurements {
        ttl: vec![probe(180, 10_000), probe(360, 0), probe(960, 10_000)],
        ..Measurements::default()
    };
    let c = calibrate(&m);
    assert_eq!(c.profile.ttl_secs, Some(180));
    assert!(c.findings.iter().any(|f| f.contains("not a plain timer")));
}

#[test]
fn the_minimum_is_the_first_size_read_back() {
    let cache = CacheRun {
        min_probes: vec![
            MinProbe {
                tokens: 300,
                read: 0,
            },
            MinProbe {
                tokens: 530,
                read: 512,
            },
        ],
        ..CacheRun::default()
    };
    let (tokens, why) = min_cacheable(&cache).unwrap();
    assert_eq!(tokens, 530);
    assert!(why.contains("between 300"), "{why}");
    assert!(min_cacheable(&CacheRun::default()).is_none());
}

#[test]
fn an_empty_run_knows_nothing() {
    let c = calibrate(&Measurements::default());
    assert_eq!(c.profile, pled_harness_types::CacheProfile::default());
    for f in [
        "p_hit",
        "granularity",
        "ttl_secs",
        "mid_edit",
        "quality_threshold_tokens",
    ] {
        assert!(c.unknown.contains(&f.to_string()), "{f}");
    }
}

#[test]
fn a_failed_baseline_leaves_the_mid_edit_unknown() {
    let failed = Outcome::Failed {
        message: "x".into(),
    };
    let ok = Outcome::Ok { input_tokens: 100 };
    let m = Measurements {
        mid_edit: Some(MidEdit::Measured {
            baseline: failed,
            edit_user: ok.clone(),
            edit_reply: ok.clone(),
            stripped: ok,
            reasoning_chars: 100,
        }),
        ..Measurements::default()
    };
    let c = calibrate(&m);
    assert_eq!(c.profile.mid_edit, MidEditLoss::None);
    assert!(c.unknown.contains(&"mid_edit".to_string()));
}
