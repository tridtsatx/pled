//! A static fallback is shown while a live catalog cannot be fetched, never
//! stored as if it were the catalog; a later request fetches again once the
//! back-off allows.

use std::sync::Arc;
use std::time::Duration;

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

fn ids(models: &[ModelInfo]) -> Vec<&str> {
    models.iter().map(|m| m.route.model.as_str()).collect()
}

/// A provider whose live fetch fails, with a two-model static fallback.
fn blocked() -> Arc<MockProvider> {
    let mock = Arc::new(MockProvider::new("devin"));
    mock.set_fallback_models(vec![model("devin", "a"), model("devin", "b")]);
    mock.set_list_models_error(Some("region blocked".to_string()));
    mock
}

#[test]
fn backoff_doubles_and_is_bounded() {
    let at = |streak| {
        Failure {
            at: Instant::now(),
            streak,
        }
        .backoff()
    };
    assert_eq!(at(1), RETRY_AFTER);
    assert_eq!(at(2), RETRY_AFTER * 2);
    assert_eq!(at(3), RETRY_AFTER * 4);
    assert_eq!(at(40), MAX_RETRY_AFTER);
    assert_eq!(at(u32::MAX), MAX_RETRY_AFTER);
}

#[tokio::test]
async fn failed_cold_fetch_shows_the_fallback_and_stores_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("catalog.json");
    let cache = Arc::new(CatalogCache::new(
        Some(file.clone()),
        86400,
        DEFAULT_MAX_MODELS_PER_PROVIDER,
    ));
    let mock = blocked();
    let provider: Arc<dyn Provider> = mock.clone();

    let shown = cache.get_models_for_provider("devin", &provider).await;
    assert_eq!(ids(&shown), ["a", "b"]);
    assert!(cache.get_cached_models("devin").is_none(), "not in memory");
    assert!(!file.exists(), "not on disk");
}

#[tokio::test]
async fn the_next_request_after_the_backoff_fetches_the_real_catalog() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("catalog.json");
    let cache = Arc::new(CatalogCache::new(
        Some(file.clone()),
        86400,
        DEFAULT_MAX_MODELS_PER_PROVIDER,
    ));
    let mock = blocked();
    let provider: Arc<dyn Provider> = mock.clone();

    cache.get_models_for_provider("devin", &provider).await;
    assert_eq!(mock.list_models_count(), 1);

    // Inside the back-off a read neither refetches nor waits on the network.
    let again = cache.get_models_for_provider("devin", &provider).await;
    assert_eq!(ids(&again), ["a", "b"]);
    assert_eq!(mock.list_models_count(), 1, "backed off");

    // The server answers again; the back-off has run out.
    mock.set_list_models_error(None);
    mock.set_models(vec![
        model("devin", "x"),
        model("devin", "y"),
        model("devin", "z"),
    ]);
    cache.age_failure("devin", MAX_RETRY_AFTER);

    let live = cache.get_models_for_provider("devin", &provider).await;
    assert_eq!(ids(&live), ["x", "y", "z"]);
    assert_eq!(mock.list_models_count(), 2);
    assert_eq!(cache.get_cached_models("devin").map(|m| m.len()), Some(3));
    let disk = load_disk_cache(&file).expect("persisted");
    assert_eq!(disk.providers["devin"].models.len(), 3);
}

#[tokio::test]
async fn nowait_reads_retry_after_the_backoff_too() {
    let cache = Arc::new(CatalogCache::new(
        None,
        86400,
        DEFAULT_MAX_MODELS_PER_PROVIDER,
    ));
    let mock = blocked();
    let provider: Arc<dyn Provider> = mock.clone();

    let (shown, waiter) = cache.models_nowait("devin", &provider);
    assert_eq!(ids(&shown), ["a", "b"]);
    tokio::time::timeout(Duration::from_secs(5), waiter.expect("fetch started"))
        .await
        .expect("the failed fetch still wakes its waiter");

    let (shown, waiter) = cache.models_nowait("devin", &provider);
    assert_eq!(ids(&shown), ["a", "b"]);
    assert!(waiter.is_none(), "backed off");

    mock.set_list_models_error(None);
    mock.set_models(vec![model("devin", "live")]);
    cache.age_failure("devin", MAX_RETRY_AFTER);
    let (_, waiter) = cache.models_nowait("devin", &provider);
    tokio::time::timeout(Duration::from_secs(5), waiter.expect("retried"))
        .await
        .expect("waiter wakes");
    let (shown, _) = cache.models_nowait("devin", &provider);
    assert_eq!(ids(&shown), ["live"]);
}

#[tokio::test]
async fn a_caller_waiting_on_a_failing_fetch_gets_the_fallback_not_nothing() {
    let cache = Arc::new(CatalogCache::new(
        None,
        86400,
        DEFAULT_MAX_MODELS_PER_PROVIDER,
    ));
    let mock = blocked();
    let gate = mock.gate_list_models();
    let provider: Arc<dyn Provider> = mock.clone();

    let mut starter = std::pin::pin!(cache.get_models_for_provider("devin", &provider));
    let mut waiter = std::pin::pin!(cache.get_models_for_provider("devin", &provider));
    assert!(futures::poll!(&mut starter).is_pending());
    assert!(cache.refresh_in_flight("devin").is_some());
    assert!(futures::poll!(&mut waiter).is_pending());
    assert_eq!(mock.list_models_count(), 1);
    gate.close();

    let (first, second) = tokio::join!(starter, waiter);
    assert_eq!(ids(&first), ["a", "b"]);
    assert_eq!(ids(&second), ["a", "b"]);
}

#[tokio::test]
async fn an_explicit_refresh_ignores_the_backoff() {
    let cache = Arc::new(CatalogCache::new(
        None,
        86400,
        DEFAULT_MAX_MODELS_PER_PROVIDER,
    ));
    let mock = blocked();
    let provider: Arc<dyn Provider> = mock.clone();
    cache.get_models_for_provider("devin", &provider).await;

    mock.set_list_models_error(None);
    mock.set_models(vec![model("devin", "live")]);
    let live = cache.force_refresh("devin", &provider).await;
    assert_eq!(ids(&live), ["live"]);
}
