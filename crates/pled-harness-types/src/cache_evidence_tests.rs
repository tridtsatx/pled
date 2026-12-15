use super::*;

fn append(gap_secs: u32, expected: u64, read: u64) -> CacheObservation {
    CacheObservation::Append {
        gap_secs,
        expected_tokens: expected,
        read_tokens: read,
    }
}

fn cut(gap_secs: u32, kept: u64, read: u64) -> CacheObservation {
    CacheObservation::Cut {
        gap_secs,
        kept_tokens: kept,
        read_tokens: read,
    }
}

#[test]
fn short_gap_requests_feed_a_running_mean_then_an_ewma() {
    let mut ev = CacheEvidence::default();
    for _ in 0..3 {
        ev.fold(append(5, 10_000, 10_000), 1024);
    }
    ev.fold(append(5, 10_000, 0), 1024);
    assert_eq!(ev.p_samples, 4);
    assert!((ev.p_hit - 0.75).abs() < 1e-6);
    for _ in 0..200 {
        ev.fold(append(5, 10_000, 10_000), 1024);
    }
    assert!(ev.p_hit > 0.99);
    assert_eq!((ev.ttl_lo_secs, ev.ttl_hi_secs), (None, None));
}

#[test]
fn a_prefix_below_the_cacheable_minimum_says_nothing() {
    let mut ev = CacheEvidence::default();
    assert!(!ev.fold(append(5, 500, 0), 1024));
    assert_eq!(ev, CacheEvidence::default());
}

#[test]
fn long_gaps_bracket_the_lifetime() {
    let mut ev = CacheEvidence::default();
    ev.fold(append(180, 10_000, 10_000), 1024);
    ev.fold(append(400, 10_000, 0), 1024);
    assert_eq!((ev.ttl_lo_secs, ev.ttl_hi_secs), (Some(180), Some(400)));
    // Inside the proven-alive gap a miss is the cache's flakiness: p_hit, not the bracket.
    ev.fold(append(120, 10_000, 0), 1024);
    assert_eq!((ev.ttl_lo_secs, ev.ttl_hi_secs), (Some(180), Some(400)));
    assert_eq!(ev.p_samples, 1);
    // A hit past the recorded miss moves the lower bound up and drops the stale miss.
    ev.fold(append(900, 10_000, 9_000), 1024);
    assert_eq!((ev.ttl_lo_secs, ev.ttl_hi_secs), (Some(900), None));
}

#[test]
fn apply_keeps_a_prior_inside_the_bracket_and_never_claims_an_unseen_warm_cache() {
    let mut ev = CacheEvidence::default();
    ev.fold(append(180, 10_000, 10_000), 1024);
    ev.fold(append(400, 10_000, 0), 1024);
    let mut p = CacheProfile {
        ttl_secs: Some(300),
        ..CacheProfile::default()
    };
    ev.apply(&mut p);
    assert_eq!(p.ttl_secs, Some(300));
    // A 30-minute prior against a miss after 400 s falls to the longest gap seen alive.
    let mut p = CacheProfile {
        ttl_secs: Some(1800),
        ..CacheProfile::default()
    };
    ev.apply(&mut p);
    assert_eq!(p.ttl_secs, Some(180));
    // A miss alone refutes a prior and a quarter under the miss replaces it, but it does
    // not invent a lifetime where none was known.
    let mut only_miss = CacheEvidence::default();
    only_miss.fold(append(400, 10_000, 0), 1024);
    let mut p = CacheProfile {
        ttl_secs: Some(1800),
        ..CacheProfile::default()
    };
    only_miss.apply(&mut p);
    assert_eq!(p.ttl_secs, Some(300));
    let mut unknown = CacheProfile::default();
    only_miss.apply(&mut unknown);
    assert_eq!(unknown.ttl_secs, None);
    let mut shorter = CacheProfile {
        ttl_secs: Some(300),
        ..Default::default()
    };
    only_miss.apply(&mut shorter);
    assert_eq!(shorter.ttl_secs, Some(300));
}

/// One miss at a 120 s gap against a 5-minute prior used to leave no lifetime at all: the
/// cache then read as warm after any gap and the idle modes switched themselves off.
#[test]
fn one_early_miss_lowers_the_lifetime_instead_of_removing_it() {
    let mut ev = CacheEvidence::default();
    ev.fold(append(120, 10_000, 0), 1024);
    assert_eq!((ev.ttl_lo_secs, ev.ttl_hi_secs), (None, Some(120)));
    let mut p = CacheProfile {
        ttl_secs: Some(300),
        ..CacheProfile::default()
    };
    ev.apply(&mut p);
    assert_eq!(p.ttl_secs, Some(90));
    // Never under the gap every provider is sure to cover.
    let mut ev = CacheEvidence::default();
    ev.fold(append(SHORT_GAP_SECS + 1, 10_000, 0), 1024);
    let mut p = CacheProfile {
        ttl_secs: Some(300),
        ..CacheProfile::default()
    };
    ev.apply(&mut p);
    assert_eq!(p.ttl_secs, Some(SHORT_GAP_SECS));
    // A later hit past the miss restores the prior.
    ev.fold(append(200, 10_000, 10_000), 1024);
    let mut p = CacheProfile {
        ttl_secs: Some(300),
        ..CacheProfile::default()
    };
    ev.apply(&mut p);
    assert_eq!(p.ttl_secs, Some(300));
}

#[test]
fn thin_evidence_only_lowers_the_prior() {
    // Two full reads against a 0.8 prior: not enough to claim more than the prior.
    let mut ev = CacheEvidence::default();
    ev.fold(append(5, 10_000, 10_000), 1024);
    ev.fold(append(5, 10_000, 10_000), 1024);
    let mut p = CacheProfile {
        p_hit: 0.8,
        ..CacheProfile::default()
    };
    ev.apply(&mut p);
    assert_eq!(p.p_hit, 0.8);
    // A miss among few samples is believed at once.
    ev.fold(append(5, 10_000, 0), 1024);
    let mut p = CacheProfile::default();
    ev.apply(&mut p);
    assert!((p.p_hit - 2.0 / 3.0).abs() < 1e-6, "{}", p.p_hit);
}

/// The review's case: five appends that each read exactly half the prefix were five
/// "hits" and became p_hit = 1. Money is in read tokens: the share is one half.
#[test]
fn half_read_prefixes_are_a_half_not_a_hit() {
    let mut ev = CacheEvidence::default();
    for _ in 0..MIN_P_SAMPLES {
        ev.fold(append(5, 10_000, 5_000), 1024);
    }
    let mut p = CacheProfile::default();
    ev.apply(&mut p);
    assert!((p.p_hit - 0.5).abs() < 1e-6, "{}", p.p_hit);
}

/// Cuts on a best-effort cache: nothing promised without traffic; with it, the share
/// read back, not a certain zero.
#[test]
fn cut_reuse_is_the_share_read_back_after_cuts() {
    let best_effort = CacheProfile {
        granularity: CacheGranularity::BestEffort,
        ..CacheProfile::default()
    };
    assert_eq!(best_effort.cut_reuse(), 0.0);
    let mut ev = CacheEvidence::default();
    for read in [0, 6_000, 6_000] {
        ev.fold(cut(5, 10_000, read), 1024);
    }
    let mut p = CacheProfile::default();
    ev.apply(&mut p);
    assert!((p.cut_reuse() - 0.4).abs() < 1e-6, "{}", p.cut_reuse());
}

#[test]
fn cuts_after_a_cold_gap_are_not_counted() {
    let mut ev = CacheEvidence::default();
    assert!(!ev.fold(cut(1000, 20_000, 0), 1024));
    assert_eq!(ev.cuts, 0);
}

fn after_cuts(cuts: &[(u64, u64)], prior: CacheGranularity) -> CacheGranularity {
    let mut ev = CacheEvidence::default();
    for (kept, read) in cuts {
        ev.fold(cut(10, *kept, *read), 1024);
    }
    let mut p = CacheProfile {
        granularity: prior,
        ..CacheProfile::default()
    };
    ev.apply(&mut p);
    p.granularity
}

#[test]
fn only_cuts_that_read_nothing_change_the_granularity() {
    // Kept sizes are estimates, so near-exact or stepped reuse says nothing new.
    let exact = [(30_000, 30_000), (12_000, 11_996), (50_000, 50_000)];
    assert_eq!(
        after_cuts(&exact, CacheGranularity::BestEffort),
        CacheGranularity::BestEffort
    );
    let stepped = [(30_000, 29_952), (12_000, 11_904), (50_000, 49_920)];
    assert_eq!(
        after_cuts(&stepped, CacheGranularity::ExactToken),
        CacheGranularity::ExactToken
    );
    // Cuts that read nothing: no guarantee, unless the prior is a breakpoint cache.
    let none = [(30_000, 0), (12_000, 0), (50_000, 0)];
    assert_eq!(
        after_cuts(&none, CacheGranularity::ExactToken),
        CacheGranularity::BestEffort
    );
    let breakpoints = CacheGranularity::Breakpoints {
        lookback_blocks: 20,
        max_breakpoints: 4,
    };
    assert_eq!(after_cuts(&none, breakpoints), breakpoints);
    assert_eq!(after_cuts(&exact, breakpoints), breakpoints);
    // Too few cuts to say.
    assert_eq!(
        after_cuts(&none[..2], CacheGranularity::ExactToken),
        CacheGranularity::ExactToken
    );
}

#[test]
fn evidence_round_trips_through_json_and_old_rows_default() {
    let mut ev = CacheEvidence::default();
    ev.fold(append(5, 10_000, 10_000), 1024);
    let json = serde_json::to_string(&ev).unwrap();
    assert_eq!(serde_json::from_str::<CacheEvidence>(&json).unwrap(), ev);
    assert_eq!(
        serde_json::from_str::<CacheEvidence>("{}").unwrap(),
        CacheEvidence::default()
    );
}
