use std::cell::Cell;

use super::*;

fn route(model: &str) -> ModelRoute {
    ModelRoute::new("p", model)
}

#[test]
fn a_route_is_rated_once_until_the_catalog_moves() {
    let cache = TierCache::default();
    let generation = Cell::new(1);
    let rated = Cell::new(0);
    let rate = || {
        rated.set(rated.get() + 1);
        Some(ModelTier::Flash)
    };
    for _ in 0..3 {
        let tier = cache.get_or_rate(|| generation.get(), None, &route("m"), rate);
        assert_eq!(tier, Some(ModelTier::Flash));
    }
    assert_eq!(rated.get(), 1);
    generation.set(2);
    cache.get_or_rate(|| generation.get(), None, &route("m"), rate);
    assert_eq!(rated.get(), 2);
    cache.clear();
    cache.get_or_rate(|| generation.get(), None, &route("m"), rate);
    assert_eq!(rated.get(), 3);
}

#[test]
fn an_answer_rated_while_the_catalog_moved_is_not_kept() {
    let cache = TierCache::default();
    let generation = Cell::new(1);
    let rated = Cell::new(0);
    let rate = || {
        rated.set(rated.get() + 1);
        generation.set(generation.get() + 1);
        None
    };
    cache.get_or_rate(|| generation.get(), None, &route("m"), rate);
    cache.get_or_rate(
        || generation.get(),
        None,
        &route("m"),
        || {
            rated.set(rated.get() + 1);
            None
        },
    );
    assert_eq!(rated.get(), 2);
}

#[test]
fn the_cache_starts_over_at_its_cap() {
    let cache = TierCache::default();
    for i in 0..=TIER_CACHE_CAP {
        cache.get_or_rate(|| 0, None, &route(&format!("m{i}")), || None);
    }
    let len = cache.0.lock().unwrap().tiers.len();
    assert!(len <= TIER_CACHE_CAP, "{len}");
}
