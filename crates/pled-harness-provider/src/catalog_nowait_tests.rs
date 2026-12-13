//! `models_nowait`: the request path never waits on a provider's network.

use std::sync::Arc;
use std::time::{Duration, Instant};

use pled_harness_types::{ModelInfo, ModelRoute};

use super::*;
use crate::mock::MockProvider;

fn model(provider: &str, name: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, name),
        display_name: name.to_string(),
        ..Default::default()
    }
}

fn cache() -> Arc<CatalogCache> {
    Arc::new(CatalogCache::new(None, 10, DEFAULT_MAX_MODELS_PER_PROVIDER))
}

#[tokio::test]
async fn cold_provider_that_hangs_does_not_block_the_read() {
    let cache = cache();
    let hung = Arc::new(MockProvider::new("hung"));
    // Far beyond REFRESH_TIMEOUT: the refresh never answers within the test.
    hung.set_list_models_delay(Duration::from_secs(3600));
    let hung_dyn: Arc<dyn Provider> = hung.clone();

    let started = Instant::now();
    let (models, waiter) = cache.models_nowait("hung", &hung_dyn);
    assert!(started.elapsed() < Duration::from_millis(500));
    assert!(models.is_empty(), "no cache, no static fallback");
    assert!(waiter.is_some(), "a background refresh was started");
}

#[tokio::test]
async fn hung_provider_does_not_delay_a_cached_one() {
    let cache = cache();
    let hung: Arc<dyn Provider> = {
        let m = Arc::new(MockProvider::new("hung"));
        m.set_list_models_delay(Duration::from_secs(3600));
        m
    };
    let ready: Arc<dyn Provider> = Arc::new(MockProvider::new("ready"));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    cache.seed_memory_cache("ready", now, vec![model("ready", "m1")]);

    let started = Instant::now();
    let (_, _) = cache.models_nowait("hung", &hung);
    let (models, waiter) = cache.models_nowait("ready", &ready);
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(models.len(), 1);
    assert!(waiter.is_none(), "a fresh entry starts no refresh");
}

#[tokio::test]
async fn refresh_fills_the_cache_and_wakes_the_waiter() {
    let cache = cache();
    let mock = Arc::new(MockProvider::new("p"));
    mock.set_models(vec![model("p", "live")]);
    mock.set_list_models_delay(Duration::from_millis(30));
    let dynp: Arc<dyn Provider> = mock.clone();

    let (before, waiter) = cache.models_nowait("p", &dynp);
    assert!(before.is_empty());
    tokio::time::timeout(Duration::from_secs(5), waiter.expect("refresh started"))
        .await
        .expect("waiter wakes when the refresh ends");

    let (after, waiter) = cache.models_nowait("p", &dynp);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].route.model, "live");
    assert!(waiter.is_none());
}

#[tokio::test]
async fn at_most_one_refresh_in_flight_per_provider() {
    let cache = cache();
    let mock = Arc::new(MockProvider::new("p"));
    mock.set_models(vec![model("p", "live")]);
    let gate = mock.gate_list_models();
    let dynp: Arc<dyn Provider> = mock.clone();

    let waiters: Vec<_> = (0..20)
        .map(|_| cache.models_nowait("p", &dynp).1.expect("waiter"))
        .collect();
    gate.close();
    for w in waiters {
        tokio::time::timeout(Duration::from_secs(5), w)
            .await
            .expect("every caller follows the one refresh");
    }
    assert_eq!(mock.list_models_count(), 1);
}

#[tokio::test]
async fn failed_refresh_is_not_retried_on_every_read() {
    let cache = cache();
    let mock = Arc::new(MockProvider::new("p"));
    mock.set_list_models_error(Some("boom".into()));
    let dynp: Arc<dyn Provider> = mock.clone();

    let (_, waiter) = cache.models_nowait("p", &dynp);
    waiter.expect("refresh started").await;
    assert_eq!(mock.list_models_count(), 1);

    let (_, waiter) = cache.models_nowait("p", &dynp);
    assert!(waiter.is_none(), "backing off after a failure");
    tokio::task::yield_now().await;
    assert_eq!(mock.list_models_count(), 1);

    // A login/config change drops the backoff with the rest of the entry.
    cache.invalidate("p");
    let (_, waiter) = cache.models_nowait("p", &dynp);
    assert!(waiter.is_some());
}
