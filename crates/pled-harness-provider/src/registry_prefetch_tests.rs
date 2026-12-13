//! The startup catalog prefetch never spawns an external CLI.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use futures::FutureExt;
use pled_harness_transport::{
    ANTIGRAVITY_ID, LoopTransport, SessionSpec, TransportError, TransportModel, TransportSession,
    TransportStatus,
};

use crate::registry::ProviderRegistry;
use crate::transport::TransportProvider;

struct CountingTransport {
    model_calls: AtomicUsize,
}

#[async_trait]
impl LoopTransport for CountingTransport {
    fn id(&self) -> &str {
        ANTIGRAVITY_ID
    }

    async fn status(&self) -> TransportStatus {
        TransportStatus {
            installed: true,
            version: Some("1.0.0".to_string()),
            signed_in: Some(true),
            detail: String::new(),
            login_hint: String::new(),
        }
    }

    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        self.model_calls.fetch_add(1, Ordering::SeqCst);
        Ok(vec![TransportModel {
            id: "gemini-4".to_string(),
            display_name: "Gemini 4".to_string(),
            efforts: Vec::new(),
            default_effort: None,
            context_window: None,
        }])
    }

    async fn open(&self, _spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError> {
        Err(TransportError::Unsupported("stub"))
    }
}

#[tokio::test]
async fn idle_wake_survives_warmup_and_an_independent_refresh_between_waits() {
    let mut reg = ProviderRegistry::offline();
    reg.prefetch().await;
    assert!(reg.catalog_refresh_finished().now_or_never().is_some());
    assert!(reg.catalog_refresh_finished().now_or_never().is_none());

    let api = Arc::new(crate::MockProvider::new("api"));
    api.set_list_models_error(Some("offline".into()));
    reg.insert(api);
    let (_, waiters) = reg.list_models_nowait();
    for waiter in waiters {
        waiter.await;
    }
    assert!(reg.catalog_refresh_finished().now_or_never().is_some());
    assert!(reg.catalog_refresh_finished().now_or_never().is_none());
}

#[tokio::test]
async fn startup_prefetch_skips_cli_catalogs_and_the_picker_fetches_them() {
    let transport = Arc::new(CountingTransport {
        model_calls: AtomicUsize::new(0),
    });
    let api = Arc::new(crate::MockProvider::new("api"));
    let mut reg = ProviderRegistry::empty();
    reg.insert(api.clone());
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));

    reg.prefetch_providers().await;
    assert_eq!(api.list_models_count(), 1, "API catalogs are warmed");
    assert_eq!(
        transport.model_calls.load(Ordering::SeqCst),
        0,
        "no CLI is spawned at start-up"
    );

    // The model picker asks: now the CLI catalog is fetched.
    let models = reg.list_all_models().await;
    assert_eq!(transport.model_calls.load(Ordering::SeqCst), 1);
    assert!(models.iter().any(|m| m.route.provider == ANTIGRAVITY_ID));
}
