//! Embeddings from a provider's `/embeddings` endpoint, behind the synchronous
//! [`Embedder`] trait.

use std::sync::Arc;

use pled_harness_memory::{Embedder, MemoryError};
use pled_harness_provider::{Provider, ProviderError, ProviderRegistry};
use pled_harness_types::ModelRoute;

type RouteCheck = dyn Fn(&ModelRoute) -> Result<bool, ProviderError> + Send + Sync;

/// A session may close while a blocking backfill outlives the tool that started it.
pub trait EmbeddingObserver: Send + Sync {
    /// Keep the receiver through settlement. A change stops network work; `None`
    /// refuses a new request from an already closed session.
    fn start(&self) -> Option<tokio::sync::watch::Receiver<()>>;
    fn record(&self, call: pled_harness_provider::EmbeddingCall);
    fn settled(&self);
}

pub struct ProviderEmbedder {
    provider: Arc<dyn Provider>,
    registry: ProviderRegistry,
    check: Box<RouteCheck>,
    observer: Option<Box<dyn EmbeddingObserver>>,
    route: ModelRoute,
    id: String,
    runtime: tokio::runtime::Handle,
}

impl ProviderEmbedder {
    pub(crate) fn new(
        provider: Arc<dyn Provider>,
        route: ModelRoute,
        runtime: tokio::runtime::Handle,
        registry: ProviderRegistry,
        check: impl Fn(&ModelRoute) -> Result<bool, ProviderError> + Send + Sync + 'static,
        observer: Option<Box<dyn EmbeddingObserver>>,
    ) -> Self {
        Self {
            provider,
            registry,
            check: Box::new(check),
            observer,
            id: format!("provider:{route}"),
            route,
            runtime,
        }
    }

    fn check_route(&self) -> Result<bool, ProviderError> {
        self.registry.check_model_allowed(&self.route)?;
        self.registry.check_zdr(&self.route)?;
        if !self
            .registry
            .get(&self.route.provider)
            .is_some_and(|p| Arc::ptr_eq(&p, &self.provider))
        {
            return Err(ProviderError::Config("embedding provider changed".into()));
        }
        Ok((self.check)(&self.route)? || self.registry.zdr_only())
    }
}

impl Embedder for ProviderEmbedder {
    /// Blocks on `runtime`: call from a blocking thread (`spawn_blocking`, a plain thread),
    /// never from an async worker, which would panic.
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        let check = || self.check_route();
        let result = if let Some(observer) = &self.observer {
            let Some(mut closing) = observer.start() else {
                return Err(MemoryError::Embedder(ProviderError::Cancelled.to_string()));
            };
            let (result, calls) = self.runtime.block_on(self.provider.embed_measured(
                &self.route.model,
                texts,
                check,
                async {
                    let _ = closing.changed().await;
                },
            ));
            for call in calls {
                observer.record(call);
            }
            drop(closing);
            observer.settled();
            result
        } else {
            self.runtime
                .block_on(self.provider.embed_checked(&self.route.model, texts, check))
        };
        result.map_err(|e| MemoryError::Embedder(e.to_string()))
    }

    fn id(&self) -> &str {
        &self.id
    }
}
