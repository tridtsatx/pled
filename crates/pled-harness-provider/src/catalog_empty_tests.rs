//! An empty answer from a provider is a transient failure: it never replaces a
//! populated entry and is never stored for the whole TTL.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use pled_harness_types::{ModelInfo, ModelRoute};

use super::*;
use crate::{CompletionRequest, EventStream};

fn model(name: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new("flaky", name),
        display_name: name.to_string(),
        ..Default::default()
    }
}

/// Lists one model, or nothing while `empty` is set.
struct Flaky {
    empty: AtomicBool,
}

#[async_trait]
impl Provider for Flaky {
    fn id(&self) -> &str {
        "flaky"
    }

    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Config(
            "not a completion provider".to_string(),
        ))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if self.empty.load(Ordering::SeqCst) {
            Ok(Vec::new())
        } else {
            Ok(vec![model("live")])
        }
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        ModelInfo {
            route: ModelRoute::new("flaky", model),
            ..Default::default()
        }
    }
}

fn flaky(empty: bool) -> (Arc<Flaky>, Arc<dyn Provider>) {
    let flaky = Arc::new(Flaky {
        empty: AtomicBool::new(empty),
    });
    let provider: Arc<dyn Provider> = flaky.clone();
    (flaky, provider)
}

#[tokio::test]
async fn a_cold_empty_answer_is_not_stored_and_is_retried_after_the_backoff() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("catalog.json");
    let cache = Arc::new(CatalogCache::new(
        Some(file.clone()),
        86400,
        DEFAULT_MAX_MODELS_PER_PROVIDER,
    ));
    let (flaky, provider) = flaky(true);

    assert!(
        cache
            .get_models_for_provider("flaky", &provider)
            .await
            .is_empty()
    );
    assert!(cache.get_cached_models("flaky").is_none(), "not in memory");
    assert!(!file.exists(), "not on disk for the next 24 h");

    flaky.empty.store(false, Ordering::SeqCst);
    cache.age_failure("flaky", MAX_RETRY_AFTER);
    let live = cache.get_models_for_provider("flaky", &provider).await;
    assert_eq!(live.len(), 1);
    assert_eq!(cache.get_cached_models("flaky").map(|m| m.len()), Some(1));
}

#[tokio::test]
async fn an_empty_refresh_keeps_the_populated_entry() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("catalog.json");
    let cache = Arc::new(CatalogCache::new(
        Some(file.clone()),
        86400,
        DEFAULT_MAX_MODELS_PER_PROVIDER,
    ));
    let (flaky, provider) = flaky(false);
    cache.force_refresh("flaky", &provider).await;
    assert_eq!(cache.get_cached_models("flaky").map(|m| m.len()), Some(1));

    flaky.empty.store(true, Ordering::SeqCst);
    let shown = cache.force_refresh("flaky", &provider).await;
    assert_eq!(shown.len(), 1, "the earlier list is still what is shown");
    assert_eq!(cache.get_cached_models("flaky").map(|m| m.len()), Some(1));
    let disk = load_disk_cache(&file).expect("persisted");
    assert_eq!(disk.providers["flaky"].models.len(), 1, "disk copy intact");
}
