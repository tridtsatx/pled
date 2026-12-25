use std::collections::BTreeMap;
use std::sync::Arc;

use pled_harness_provider::registry::{
    ProviderRegistry, resolve_default_route, synthesize_opencode,
};
use pled_harness_provider::{CompletionRequest, EventStream, Provider, ProviderError};
use pled_harness_types::{
    Config, ModelConfig, ModelInfo, ModelKind, ModelRoute, ProviderConfig, ProviderDefaults,
};

fn make_model(provider: &str, model: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        display_name: model.to_owned(),
        context_window: None,
        supports_reasoning: false,
        supports_vision: false,
        supported_efforts: None,
        pricing: None,
        max_output: None,
        kind: ModelKind::Chat,
        intelligence: None,
        tokens_per_sec: None,
        measured_tps: None,
        tier: None,
        tier_estimated: false,
        privacy: Default::default(),
        price_kind: Default::default(),
        promo: None,
        ..Default::default()
    }
}

struct StaticProvider {
    id: String,
    models: Vec<String>,
}

impl StaticProvider {
    fn boxed(id: &str, models: &[&str]) -> Arc<dyn Provider> {
        Arc::new(Self {
            id: id.to_owned(),
            models: models.iter().map(|m| (*m).to_owned()).collect(),
        })
    }
}

#[async_trait::async_trait]
impl Provider for StaticProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Config("unused in allowlist test".into()))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(self
            .models
            .iter()
            .map(|m| make_model(&self.id, m))
            .collect())
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        make_model(&self.id, model)
    }
}

fn registry_with(allowed: Vec<String>) -> ProviderRegistry {
    let cfg = Config {
        provider: ProviderDefaults {
            allowed_models: allowed,
            ..ProviderDefaults::default()
        },
        ..Config::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(tmp.path());
    let mut registry =
        ProviderRegistry::from_config_with_paths(&cfg, &BTreeMap::new(), None, &paths).unwrap();
    registry.insert(StaticProvider::boxed(
        "devin",
        &["swe-2-1", "claude-4-sonnet"],
    ));
    registry.insert(StaticProvider::boxed(
        "opencode",
        &["big-pickle", "minimax-m2.5-free"],
    ));
    registry.insert(StaticProvider::boxed(
        "openrouter",
        &["openai/gpt-5.5", "x-ai/grok-5"],
    ));
    registry
}

#[tokio::test]
async fn empty_allowlist_returns_all_models_including_opencode() {
    let registry = registry_with(Vec::new());
    let routes: Vec<String> = registry
        .list_all_models()
        .await
        .into_iter()
        .map(|m| m.route.to_string())
        .collect();
    assert!(routes.contains(&"devin/swe-2-1".to_owned()), "{routes:?}");
    assert!(
        routes.contains(&"opencode/big-pickle".to_owned()),
        "{routes:?}"
    );
    assert!(
        routes.contains(&"openrouter/openai/gpt-5.5".to_owned()),
        "{routes:?}"
    );
}

#[tokio::test]
async fn exact_allowlist_keeps_only_matching_model_and_hides_opencode_zen() {
    let registry = registry_with(vec!["devin/swe-2-1".to_owned()]);
    let routes: Vec<String> = registry
        .list_all_models()
        .await
        .into_iter()
        .map(|m| m.route.to_string())
        .collect();
    assert_eq!(routes, vec!["devin/swe-2-1"]);

    let refreshed: Vec<String> = registry
        .refresh_all_models()
        .await
        .into_iter()
        .map(|m| m.route.to_string())
        .collect();
    assert_eq!(refreshed, vec!["devin/swe-2-1"]);

    // Allowed route resolves; disallowed routes fail with a clear allowlist error.
    assert!(
        registry
            .resolve(&ModelRoute::new("devin", "swe-2-1"))
            .await
            .is_ok()
    );
    for denied in [
        ModelRoute::new("devin", "claude-4-sonnet"),
        ModelRoute::new("opencode", "big-pickle"),
        ModelRoute::new("openrouter", "openai/gpt-5.5"),
    ] {
        let err = match registry.resolve(&denied).await {
            Err(e) => e.to_string(),
            Ok(_) => panic!("expected {denied} to be rejected"),
        };
        assert!(err.contains("allowed_models"), "{denied}: {err}");
        assert!(err.contains("devin/swe-2-1"), "{denied}: {err}");
    }
}

#[tokio::test]
async fn wildcard_allowlist_allows_whole_provider_and_hides_others() {
    let registry = registry_with(vec!["devin/*".to_owned()]);
    let mut routes: Vec<String> = registry
        .list_all_models()
        .await
        .into_iter()
        .map(|m| m.route.to_string())
        .collect();
    routes.sort();
    assert_eq!(routes, vec!["devin/claude-4-sonnet", "devin/swe-2-1"]);
    assert!(
        registry
            .resolve(&ModelRoute::new("devin", "claude-4-sonnet"))
            .await
            .is_ok()
    );
    assert!(
        registry
            .resolve(&ModelRoute::new("opencode", "big-pickle"))
            .await
            .is_err()
    );
}

#[test]
fn resolve_default_route_skips_disallowed_opencode_zen() {
    let mut providers = BTreeMap::new();
    synthesize_opencode(&mut providers);
    providers.insert(
        "devin".to_owned(),
        ProviderConfig {
            default_model: Some("swe-2-1".to_owned()),
            models: vec![ModelConfig {
                id: "swe-2-1".to_owned(),
                ..ModelConfig::default()
            }],
            ..ProviderConfig::default()
        },
    );
    let cfg = Config {
        provider: ProviderDefaults {
            allowed_models: vec!["devin/swe-2-1".to_owned()],
            ..ProviderDefaults::default()
        },
        providers,
        ..Config::default()
    };
    assert_eq!(
        resolve_default_route(&cfg),
        Some(ModelRoute::new("devin", "swe-2-1"))
    );
}
