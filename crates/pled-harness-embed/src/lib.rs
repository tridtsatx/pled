//! Embedders for memory recall (`pled-harness-memory`'s [`Embedder`] trait), chosen by
//! `[memory] embedder`:
//!
//! - [`ProviderEmbedder`]: a provider's OpenAI-compatible `/embeddings` endpoint, through
//!   the same provider plumbing as chat (keys, proxy, retries, governor, ZDR gate).
//! - [`local`]: a model2vec static model downloaded on request and computed in-process.
//!
//! [`resolve`] turns the configuration into the embedder to use (or `None` = off), and
//! [`local::release`] is called there when the local model is no longer wanted.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod local;
mod provider;

#[cfg(test)]
mod resolve_tests;

use std::path::Path;
use std::sync::Arc;

use pled_harness_memory::Embedder;
use pled_harness_provider::{ProviderError, ProviderRegistry};
use pled_harness_types::{MemoryConfig, MemoryEmbedder, ModelKind, ModelRoute};

pub use local::{LocalEmbedder, LocalError};
pub use provider::{EmbeddingObserver, ProviderEmbedder};

#[derive(Debug, thiserror::Error)]
pub enum EmbedError {
    #[error("memory.embedding_model is empty: set it to a provider/model embedding route")]
    NoModel,
    #[error("unknown embedding model route '{0}'")]
    UnknownRoute(String),
    #[error("'{0}' is not an embedding model")]
    NotEmbeddingModel(String),
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error(transparent)]
    Local(#[from] LocalError),
}

/// Where the pieces an embedder needs live.
pub struct ResolveEnv<'a> {
    pub registry: &'a ProviderRegistry,
    /// `<data dir>/models` ([`local::models_dir`]).
    pub models_dir: &'a Path,
    /// Runtime the provider embedder blocks on from blocking threads.
    pub runtime: tokio::runtime::Handle,
}

/// The embedder `cfg` asks for; `Ok(None)` when it is off.
///
/// `provider`: the route must resolve (provider allowed, `privacy.zdr_only` satisfied) and
/// must not be a known non-embedding model. `local`: the model must be installed (never
/// downloaded here).
pub async fn resolve(
    cfg: &MemoryConfig,
    env: &ResolveEnv<'_>,
) -> Result<Option<Arc<dyn Embedder>>, EmbedError> {
    resolve_with_policy(cfg, env, |_| Ok(false), None).await
}

/// As [`resolve`], with a session check on the canonical route. The check returns
/// whether the request must carry ZDR, or an error to forbid it altogether.
/// The observer runs on the calling blocking thread and records accepted remote requests.
pub async fn resolve_with_policy(
    cfg: &MemoryConfig,
    env: &ResolveEnv<'_>,
    check: impl Fn(&ModelRoute) -> Result<bool, ProviderError> + Send + Sync + 'static,
    observer: Option<Box<dyn EmbeddingObserver>>,
) -> Result<Option<Arc<dyn Embedder>>, EmbedError> {
    if cfg.embedder != MemoryEmbedder::Local {
        local::release();
    }
    match cfg.embedder {
        MemoryEmbedder::Off => Ok(None),
        MemoryEmbedder::Provider => {
            let text = cfg.embedding_model.trim();
            if text.is_empty() {
                return Err(EmbedError::NoModel);
            }
            let mut route = env
                .registry
                .parse_route(text)
                .filter(|r| env.registry.get(&r.provider).is_some())
                .ok_or_else(|| EmbedError::UnknownRoute(text.to_string()))?;
            check(&route)?;
            let provider = env.registry.resolve(&route).await?;
            // A registry fallback is a different destination AND a different vector space.
            if provider.id() != route.provider {
                route.provider = provider.id().to_owned();
                env.registry.check_zdr(&route)?;
                check(&route)?;
            }
            // A model known to be an image, speech or rerank model only fails at the
            // endpoint. Chat is what an unrecognised id defaults to, so it is tried:
            // catalogs lag new embedding models.
            let info = provider.model_info(&route.model);
            if matches!(
                info.kind,
                ModelKind::Image
                    | ModelKind::Tts
                    | ModelKind::Stt
                    | ModelKind::Rerank
                    | ModelKind::Video
            ) {
                return Err(EmbedError::NotEmbeddingModel(route.to_string()));
            }
            Ok(Some(Arc::new(ProviderEmbedder::new(
                provider,
                route,
                env.runtime.clone(),
                env.registry.clone(),
                check,
                observer,
            ))))
        }
        MemoryEmbedder::Local => {
            let spec = local::catalog::find(&cfg.local_model)
                .ok_or_else(|| LocalError::Unknown(cfg.local_model.clone()))?;
            let embedder: Arc<dyn Embedder> = local::embedder(&spec, env.models_dir)?;
            Ok(Some(embedder))
        }
    }
}
