use pled_harness_types::{RateWindowInfo, ResetCredits};

use super::*;

fn window(used: f64) -> RateWindowInfo {
    RateWindowInfo {
        id: "5h".into(),
        utilization: used,
        resets_at: Some(10),
    }
}

fn list(available: u32) -> ResetCredits {
    ResetCredits {
        provider: "openai".into(),
        supported: true,
        available,
        credits: Vec::new(),
    }
}

#[test]
fn windows_count_only_while_fresh() {
    let c = Coordinator::default();
    assert!(c.fresh_windows("openai", 0).is_empty());
    c.note_windows("openai", &[window(0.5)], 1_000);
    assert_eq!(c.fresh_windows("openai", 1_000 + WINDOWS_FRESH_MS).len(), 1);
    assert!(
        c.fresh_windows("openai", 1_001 + WINDOWS_FRESH_MS)
            .is_empty()
    );
    assert!(c.fresh_windows("other", 1_000).is_empty());
}

#[test]
fn the_credit_list_lives_for_its_ttl_and_dies_on_invalidation() {
    let c = Coordinator::default();
    c.store_credits("openai", 0, list(2));
    assert_eq!(
        c.cached_credits("openai", CREDITS_TTL_MS)
            .map(|l| l.available),
        Some(2)
    );
    assert_eq!(c.cached_credits("openai", CREDITS_TTL_MS + 1), None);
    c.store_credits("openai", 0, list(2));
    c.invalidate_credits("openai");
    assert_eq!(c.cached_credits("openai", 1), None);
}

#[test]
fn sweeps_keep_a_minimum_distance_per_provider() {
    let c = Coordinator::default();
    assert!(c.claim_sweep("openai", 1_000));
    assert!(!c.claim_sweep("openai", 1_000 + SWEEP_MIN_INTERVAL_MS - 1));
    assert!(c.claim_sweep("other", 1_001), "providers are independent");
    assert!(c.claim_sweep("openai", 1_000 + SWEEP_MIN_INTERVAL_MS));
}

#[test]
fn one_spend_per_provider_at_a_time() {
    let c = Coordinator::default();
    let first = c.begin_redeem("openai").expect("free");
    assert!(c.begin_redeem("openai").is_none());
    assert!(c.begin_redeem("other").is_some(), "another account is free");
    drop(first);
    assert!(c.begin_redeem("openai").is_some());
}

#[test]
fn the_table_stays_bounded_and_never_drops_a_spend_in_flight() {
    let c = Coordinator::default();
    let busy = c.begin_redeem("busy").expect("free");
    for i in 0..(MAX_PROVIDERS * 3) {
        c.store_credits(&format!("p{i}"), i as i64, list(1));
    }
    assert!(c.lock().len() <= MAX_PROVIDERS);
    assert!(c.begin_redeem("busy").is_none(), "still held");
    drop(busy);
}

#[test]
fn episodes_are_kept_per_provider() {
    let c = Coordinator::default();
    c.record_attempt("openai", "k", 5);
    assert!(c.episodes("openai").is_attempted("k"));
    assert!(!c.episodes("other").is_attempted("k"));
    c.defer("openai", "k", 6);
    assert!(!c.episodes("openai").is_attempted("k"));
    assert!(c.episodes("openai").deferred_until("k").is_some());
}
