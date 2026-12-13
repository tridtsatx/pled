use std::sync::Arc;

use pled_harness_provider::{MockProvider, ProviderRegistry};
use pled_harness_types::{MemoryConfig, MemoryEmbedder};

use crate::{EmbedError, LocalError, ResolveEnv, resolve};

fn cfg(embedder: MemoryEmbedder, model: &str) -> MemoryConfig {
    MemoryConfig {
        embedder,
        embedding_model: model.to_string(),
        ..MemoryConfig::default()
    }
}

#[tokio::test]
async fn off_resolves_to_nothing_and_unset_models_are_reported() {
    let mut registry = ProviderRegistry::empty();
    registry.insert(Arc::new(MockProvider::new("mock")));
    let models = tempfile::tempdir().unwrap();
    let env = ResolveEnv {
        registry: &registry,
        models_dir: models.path(),
        runtime: tokio::runtime::Handle::current(),
    };
    assert!(
        resolve(&MemoryConfig::default(), &env)
            .await
            .unwrap()
            .is_none()
    );

    let err = resolve(&cfg(MemoryEmbedder::Provider, " "), &env)
        .await
        .err()
        .unwrap();
    assert!(matches!(err, EmbedError::NoModel));
    let err = resolve(&cfg(MemoryEmbedder::Provider, "ghost/embed-1"), &env)
        .await
        .err()
        .unwrap();
    assert!(matches!(err, EmbedError::UnknownRoute(_)), "{err:?}");

    // Local, not downloaded: a clear error, nothing fetched.
    let err = resolve(&cfg(MemoryEmbedder::Local, ""), &env)
        .await
        .err()
        .unwrap();
    assert!(
        matches!(err, EmbedError::Local(LocalError::NotDownloaded { .. })),
        "{err:?}"
    );
    let mut unknown = cfg(MemoryEmbedder::Local, "");
    unknown.local_model = "no-such-model".to_string();
    let err = resolve(&unknown, &env).await.err().unwrap();
    assert!(
        matches!(err, EmbedError::Local(LocalError::Unknown(_))),
        "{err:?}"
    );
}

#[tokio::test]
async fn session_policy_sees_the_canonical_route_and_does_not_gate_off_or_local() {
    let mut registry = ProviderRegistry::empty();
    registry.insert(Arc::new(MockProvider::new("mock")));
    registry.set_default_route(Some(pled_harness_types::ModelRoute::new("mock", "chat")));
    let models = tempfile::tempdir().unwrap();
    let env = ResolveEnv {
        registry: &registry,
        models_dir: models.path(),
        runtime: tokio::runtime::Handle::current(),
    };
    let denied = crate::resolve_with_policy(
        &cfg(MemoryEmbedder::Provider, "vendor/embedding"),
        &env,
        |route| {
            assert_eq!(route.to_string(), "mock/vendor/embedding");
            Err(pled_harness_provider::ProviderError::Config(
                "zdr_blocked".into(),
            ))
        },
        None,
    )
    .await;
    assert!(matches!(denied, Err(EmbedError::Provider(_))));
    assert!(
        crate::resolve_with_policy(&MemoryConfig::default(), &env, |_| panic!(), None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        crate::resolve_with_policy(&cfg(MemoryEmbedder::Local, ""), &env, |_| panic!(), None).await,
        Err(EmbedError::Local(LocalError::NotDownloaded { .. }))
    ));
}

#[tokio::test]
async fn a_provider_route_resolves_to_an_embedder_keyed_by_the_route() {
    let mut registry = ProviderRegistry::empty();
    registry.insert(Arc::new(MockProvider::new("mock")));
    let models = tempfile::tempdir().unwrap();
    let env = ResolveEnv {
        registry: &registry,
        models_dir: models.path(),
        runtime: tokio::runtime::Handle::current(),
    };
    let emb = resolve(
        &cfg(MemoryEmbedder::Provider, "mock/text-embedding-3-small"),
        &env,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(emb.id(), "provider:mock/text-embedding-3-small");
    // The mock has no embeddings endpoint: the error reaches the caller as an embedder
    // error (and recall falls back to BM25). Blocking call, so off the async worker.
    let err = tokio::task::spawn_blocking(move || emb.embed(&["x".to_string()]))
        .await
        .unwrap()
        .unwrap_err();
    assert!(err.to_string().contains("no embeddings endpoint"), "{err}");
}
