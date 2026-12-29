use std::collections::BTreeMap;
use std::sync::Arc;

use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_types::{Config, ModelInfo, ModelRoute, ProviderConfig, ProviderKind};

use crate::registry::{
    ProviderRegistry, ResolvedCredential, resolve_provider_credential, synthesize_builtin_providers,
};
use crate::{CompletionRequest, EventStream, Provider, ProviderError};

/// A registry for tests that list models: the always-on OpenCode Zen builtin is swapped for an
/// empty mock, or `list_all_models` would fetch its catalog from the real network.
fn offline_registry(cfg: &Config) -> ProviderRegistry {
    let mut reg =
        ProviderRegistry::from_config_with_store(cfg, &BTreeMap::new(), None).expect("registry");
    reg.insert(Arc::new(crate::MockProvider::new("opencode")));
    reg
}

#[tokio::test]
async fn a_removed_override_is_not_a_provider_price_on_reload_or_restart() {
    use crate::catalog_cache::CatalogCache;
    let mut cfg = Config::default();
    cfg.providers.insert(
        "custom".into(),
        ProviderConfig {
            base_url: "http://127.0.0.1:9".into(),
            models: vec![pled_harness_types::ModelConfig {
                id: "local".into(),
                ..Default::default()
            }],
            catalog: false,
            ..Default::default()
        },
    );
    cfg.pricing.insert("local".into(), Default::default());
    let dir = tempfile::tempdir().unwrap();
    let cache = || {
        Arc::new(CatalogCache::new(
            Some(dir.path().join("catalog.json")),
            86400,
            10,
        ))
    };
    let route = ModelRoute::new("custom", "local");
    let reg = offline_registry(&cfg).with_catalog_cache(cache());
    let read = |reg: &ProviderRegistry| reg.get("custom").unwrap();
    reg.catalog_cache()
        .force_refresh("custom", &read(&reg))
        .await;
    assert!(reg.route_pricing(&route).is_some());
    cfg.pricing.clear();
    let fresh = offline_registry(&cfg).with_catalog_cache(cache());
    let models = fresh
        .catalog_cache()
        .get_models_for_provider("custom", &read(&fresh))
        .await;
    assert_eq!(models[0].route, route);
    assert_eq!(fresh.route_pricing(&route), None);
    reg.reload(&cfg, &BTreeMap::new(), None).unwrap();
    assert_eq!(reg.route_pricing(&route), None);
}

#[test]
fn retired_provider_does_not_block_other_accounts_or_settings() {
    let dir = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(dir.path());
    let vendor = "google";
    let retired = format!("{vendor}-ai-ultra");
    let file = dir.path().join("auth.json");
    let data = serde_json::json!({"version": 1, "providers": {
        &retired: {"active": "old", "accounts": [
            {"label": "old", "kind": "oauth", "access": "expired", "extra": {"legacy": true}}
        ]},
        "gateway": {"active": "work", "accounts": [
            {"label": "work", "kind": "api_key", "access": "saved"}
        ]}
    }});
    std::fs::write(&file, data.to_string()).unwrap();
    let store = AuthStore::load_from(file).unwrap();
    assert_eq!(store.get("gateway").unwrap().access, "saved");

    // A saved deployment names its dialect; a builtin override only has pins or a proxy.
    for entry in [
        format!("dialect = \"{vendor}_interactions\""),
        "proxy = \"none\"".into(),
    ] {
        std::fs::write(
            paths.providers_file(),
            format!("[providers.{retired}]\n{entry}\n[providers.gateway]\nbase_url = 'https://gateway.test'\npriority = 7\n"),
        ).unwrap();
        let (cfg, report) = pled_harness_config::load_with_report(&paths.config_file).unwrap();
        if entry.starts_with("dialect") {
            assert_eq!(report.issues[0].key, format!("providers.{retired}.dialect"));
            assert!(!cfg.providers.contains_key(&retired));
        }
        assert_eq!(cfg.providers["gateway"].priority, 7);
        let keys = BTreeMap::new();
        let reg =
            ProviderRegistry::from_config_with_paths(&cfg, &keys, Some(&store), &paths).unwrap();
        assert!(reg.get(&retired).is_none());
        assert!(reg.get("gateway").is_some());
        reg.reload(&cfg, &keys, Some(&store)).unwrap();
        assert!(reg.get(&retired).is_none());
        assert!(reg.get("gateway").is_some());
    }
}

#[test]
fn test_registry_from_config_empty_base_url() {
    let mut providers = BTreeMap::new();
    providers.insert(
        "empty_prov".to_string(),
        ProviderConfig {
            kind: Default::default(),
            base_url: "   ".to_string(),
            api_key: None,
            api_key_env: None,
            models: vec![],
            catalog: false,
            context_window: None,
            reasoning: None,
            effort_map: BTreeMap::new(),
            extra_body: None,
            headers: BTreeMap::new(),
            proxy: None,
            ..Default::default()
        },
    );

    let cfg = Config {
        providers,
        ..Config::default()
    };

    let api_keys = BTreeMap::new();
    let tmp = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(tmp.path());
    let res = ProviderRegistry::from_config_with_paths(&cfg, &api_keys, None, &paths);
    assert!(res.is_err());
    let err = match res {
        Err(e) => e,
        Ok(_) => panic!("expected error"),
    };
    match err {
        ProviderError::Config(msg) => {
            assert!(msg.contains("empty base_url"));
        }
        other => panic!("expected Config error, got {other:?}"),
    }
}

#[test]
fn test_registry_from_config_and_routes() {
    let mut providers = BTreeMap::new();
    providers.insert(
        "openrouter".to_string(),
        ProviderConfig {
            kind: Default::default(),
            base_url: "https://openrouter.ai/api/v1".to_string(),
            api_key: None,
            api_key_env: None,
            models: vec![],
            catalog: false,
            context_window: None,
            reasoning: None,
            effort_map: BTreeMap::new(),
            extra_body: None,
            headers: BTreeMap::new(),
            proxy: None,
            ..Default::default()
        },
    );

    let cfg = Config {
        providers,
        provider: pled_harness_types::ProviderDefaults {
            default: Some("openrouter/openai/gpt-5.5".to_string()),
            ..pled_harness_types::ProviderDefaults::default()
        },
        ..Config::default()
    };

    let mut api_keys = BTreeMap::new();
    api_keys.insert("openrouter".to_string(), Some("sk-or-test".to_string()));

    let tmp = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(tmp.path());
    let reg = ProviderRegistry::from_config_with_paths(&cfg, &api_keys, None, &paths)
        .expect("valid registry");
    assert_eq!(
        reg.default_route(),
        Some(ModelRoute::new("openrouter", "openai/gpt-5.5"))
    );

    let prov = reg.get("openrouter");
    assert!(prov.is_some());
    assert_eq!(prov.unwrap().id(), "openrouter");

    let parsed = reg.parse_route("meta-llama/llama-3");
    assert_eq!(
        parsed,
        Some(ModelRoute::new("openrouter", "meta-llama/llama-3"))
    );
}

#[test]
fn test_credential_precedence_config_beats_env_beats_store() {
    let temp_dir = tempfile::tempdir().unwrap();
    let mut store = AuthStore::new_empty(temp_dir.path().join("auth.json"));
    store.upsert(
        "my_provider",
        Account {
            label: "store-acc".to_string(),
            kind: "oauth".to_string(),
            access: "tok-store-123".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );

    // 1. Explicit config key beats both env and store
    let pcfg_explicit = ProviderConfig {
        kind: ProviderKind::OpenAi,
        base_url: "https://example.com/v1".to_string(),
        api_key: Some("key-config-explicit".to_string()),
        api_key_env: Some("MY_ENV_KEY".to_string()),
        ..ProviderConfig::default()
    };
    let mut env_keys = BTreeMap::new();
    env_keys.insert("my_provider".to_string(), Some("key-from-env".to_string()));

    let res = resolve_provider_credential("my_provider", &pcfg_explicit, &env_keys, Some(&store));
    assert_eq!(
        res,
        ResolvedCredential::ConfigApiKey("key-config-explicit".to_string())
    );

    // 2. Env key beats store when config api_key is None
    let pcfg_env = ProviderConfig {
        kind: ProviderKind::OpenAi,
        base_url: "https://example.com/v1".to_string(),
        api_key: None,
        api_key_env: Some("MY_ENV_KEY".to_string()),
        ..ProviderConfig::default()
    };
    let res = resolve_provider_credential("my_provider", &pcfg_env, &env_keys, Some(&store));
    assert_eq!(
        res,
        ResolvedCredential::EnvApiKey("key-from-env".to_string())
    );

    // 3. Store is used when neither config api_key nor env is present
    let pcfg_none = ProviderConfig {
        kind: ProviderKind::OpenAi,
        base_url: "https://example.com/v1".to_string(),
        api_key: None,
        api_key_env: None,
        ..ProviderConfig::default()
    };
    let empty_env_keys = BTreeMap::new();
    let res = resolve_provider_credential("my_provider", &pcfg_none, &empty_env_keys, Some(&store));
    match res {
        ResolvedCredential::StoreOAuth(acc) => {
            assert_eq!(acc.access, "tok-store-123");
            assert_eq!(acc.label, "store-acc");
        }
        other => panic!("expected StoreOAuth, got {other:?}"),
    }

    // 4. None when store doesn't have it either
    let res_missing =
        resolve_provider_credential("unknown_prov", &pcfg_none, &empty_env_keys, Some(&store));
    assert_eq!(res_missing, ResolvedCredential::None);
}

#[test]
fn test_transport_selection_per_kind() {
    let temp_dir = tempfile::tempdir().unwrap();
    let mut store = AuthStore::new_empty(temp_dir.path().join("auth.json"));
    store.upsert(
        "moonshot",
        Account {
            label: "moonshot-key".to_string(),
            kind: "api_key".to_string(),
            access: "moonshot-token".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );

    let mut providers = BTreeMap::new();
    providers.insert(
        "my-openai".to_string(),
        ProviderConfig {
            kind: ProviderKind::OpenAi,
            base_url: "https://api.openai.com/v1".to_string(),
            api_key: Some("sk-openai".to_string()),
            ..ProviderConfig::default()
        },
    );
    providers.insert(
        "my-codex".to_string(),
        ProviderConfig {
            kind: ProviderKind::Codex,
            base_url: "https://api.openai.com/v1".to_string(),
            api_key: Some("sk-codex".to_string()),
            ..ProviderConfig::default()
        },
    );

    let cfg = Config {
        providers,
        ..Config::default()
    };

    let reg = ProviderRegistry::from_config_with_store(&cfg, &BTreeMap::new(), Some(&store))
        .expect("builds transports");

    assert!(reg.get("my-openai").is_some());
    assert!(reg.get("moonshot").is_some());
    assert!(reg.get("my-codex").is_some());

    // Devin builds like any other transport now that the protocol is implemented.
    let mut devin_providers = BTreeMap::new();
    devin_providers.insert(
        "my-devin".to_string(),
        ProviderConfig {
            kind: ProviderKind::Devin,
            base_url: "https://api.devin.ai".to_string(),
            ..ProviderConfig::default()
        },
    );
    let devin_cfg = Config {
        providers: devin_providers,
        ..Config::default()
    };
    let devin_res =
        ProviderRegistry::from_config_with_store(&devin_cfg, &BTreeMap::new(), Some(&store));
    let devin_reg = devin_res.expect("devin registry builds");
    assert!(
        devin_reg.get("my-devin").is_some(),
        "devin transport is wired"
    );

    // OpenCode builds OpenCodeProvider transport
    let mut opencode_providers = BTreeMap::new();
    opencode_providers.insert(
        "my-opencode".to_string(),
        ProviderConfig {
            kind: ProviderKind::OpenCode,
            base_url: "https://opencode.ai/zen/v1".to_string(),
            ..ProviderConfig::default()
        },
    );
    let opencode_cfg = Config {
        providers: opencode_providers,
        ..Config::default()
    };
    let opencode_reg =
        ProviderRegistry::from_config_with_store(&opencode_cfg, &BTreeMap::new(), None)
            .expect("opencode registry builds");
    assert!(
        opencode_reg.get("my-opencode").is_some(),
        "opencode transport is wired"
    );
}

#[test]
fn test_synthesized_builtin_providers() {
    let temp_dir = tempfile::tempdir().unwrap();
    let mut store = AuthStore::new_empty(temp_dir.path().join("auth.json"));
    store.upsert(
        "openrouter",
        Account {
            label: "openrouter-1".to_string(),
            kind: "api_key".to_string(),
            access: "sk-or-test".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );
    store.upsert(
        "openai",
        Account {
            label: "openai-1".to_string(),
            kind: "oauth".to_string(),
            access: "openai-oauth-token".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );

    let mut extra = serde_json::Map::new();
    extra.insert(
        "api_server_url".to_string(),
        serde_json::Value::String("https://api.devin.ai/rpc".to_string()),
    );
    store.upsert(
        "devin",
        Account {
            label: "devin-1".to_string(),
            kind: "oauth".to_string(),
            access: "devin-api-key".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra,
        },
    );

    let mut providers = BTreeMap::new();
    synthesize_builtin_providers(&mut providers, &store);

    // openrouter synthesized from its stored key
    let openrouter_cfg = &providers["openrouter"];
    assert_eq!(openrouter_cfg.kind, ProviderKind::OpenAi);
    assert_eq!(openrouter_cfg.base_url, "https://openrouter.ai/api/v1");
    assert_eq!(
        openrouter_cfg.api_key_env.as_deref(),
        Some("OPENROUTER_API_KEY")
    );
    assert!(!providers.contains_key("anthropic"));
    assert!(!providers.contains_key("claude"));

    // openai synthesized
    assert!(providers.contains_key("openai"));
    let openai_cfg = &providers["openai"];
    assert_eq!(openai_cfg.kind, ProviderKind::Codex);
    assert_eq!(openai_cfg.base_url, "https://api.openai.com/v1");

    // devin synthesized
    assert!(providers.contains_key("devin"));
    let devin_cfg = &providers["devin"];
    assert_eq!(devin_cfg.kind, ProviderKind::Devin);
    assert_eq!(devin_cfg.base_url, "https://api.devin.ai/rpc");

    // opencode synthesized (unconditionally, even without store entry)
    assert!(providers.contains_key("opencode"));
    let opencode_cfg = &providers["opencode"];
    assert_eq!(opencode_cfg.kind, ProviderKind::OpenCode);
    assert_eq!(opencode_cfg.base_url, "https://opencode.ai/zen/v1");
    assert_eq!(opencode_cfg.api_key.as_deref(), Some("public"));
    assert!(
        opencode_cfg.headers.is_empty(),
        "opencode headers are injected dynamically per request, not statically in config"
    );

    // from_config_with_store with empty config builds synthesized providers
    let empty_cfg = Config::default();
    let reg = ProviderRegistry::from_config_with_store(&empty_cfg, &BTreeMap::new(), Some(&store))
        .expect("builds synthesized registry");

    assert!(reg.get("openrouter").is_some());
    assert!(reg.get("openai").is_some());
    assert!(reg.get("opencode").is_some());
}

#[test]
fn test_devin_api_server_url_from_extra() {
    let temp_dir = tempfile::tempdir().unwrap();
    let mut store = AuthStore::new_empty(temp_dir.path().join("auth.json"));
    let mut extra = serde_json::Map::new();
    extra.insert(
        "api_server_url".to_string(),
        serde_json::Value::String("https://custom.devin.endpoint.test".to_string()),
    );
    store.upsert(
        "devin",
        Account {
            label: "devin-acc".to_string(),
            kind: "oauth".to_string(),
            access: "devin-key".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra,
        },
    );

    let mut providers = BTreeMap::new();
    synthesize_builtin_providers(&mut providers, &store);

    let devin = providers.get("devin").expect("devin synthesized");
    assert_eq!(devin.base_url, "https://custom.devin.endpoint.test");
    assert_eq!(devin.kind, ProviderKind::Devin);
}

#[tokio::test]
async fn test_resolve_refreshes_token_when_changed() {
    let temp_dir = tempfile::tempdir().unwrap();
    let mut store = AuthStore::new_empty(temp_dir.path().join("auth.json"));
    store.upsert(
        "moonshot",
        Account {
            label: "moonshot-1".to_string(),
            kind: "oauth".to_string(),
            access: "initial-token".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );

    store
        .save()
        .expect("persist store so a refresh reads the same file");

    let empty_cfg = Config::default();
    let mut reg =
        ProviderRegistry::from_config_with_store(&empty_cfg, &BTreeMap::new(), Some(&store))
            .expect("registry");

    let route = ModelRoute::new("moonshot", "kimi-k3");
    let initial_prov = reg.resolve(&route).await.expect("resolve initial");
    assert_eq!(initial_prov.id(), "moonshot");

    // Register token refresher that produces a new token
    let refreshed_token = Arc::new(std::sync::Mutex::new("refreshed-token-xyz".to_string()));
    let refresher_token_clone = Arc::clone(&refreshed_token);
    reg.set_token_refresher(Arc::new(move |_prov| {
        let tok = refresher_token_clone.lock().unwrap().clone();
        Box::pin(async move { Ok(tok) })
    }));

    let refreshed_prov = reg.resolve(&route).await.expect("resolve refreshed");
    assert_eq!(refreshed_prov.id(), "moonshot");

    // Provider in registry was rebuilt with the fresh token
    let current_token = reg.store_providers.read().unwrap().get("moonshot").cloned();
    assert_eq!(current_token.as_deref(), Some("refreshed-token-xyz"));
}

struct FailingProvider;

#[async_trait::async_trait]
impl Provider for FailingProvider {
    fn id(&self) -> &str {
        "failing"
    }
    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Transport("down".to_string()))
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Err(ProviderError::Transport(
            "models endpoint unreachable".to_string(),
        ))
    }
    fn model_info(&self, model: &str) -> ModelInfo {
        ModelInfo {
            route: ModelRoute::new("failing", model),
            display_name: model.to_string(),
            context_window: None,
            supports_reasoning: false,
            supports_vision: false,
            supported_efforts: None,
            pricing: None,
            ..Default::default()
        }
    }
}

struct SuccessProvider;

#[async_trait::async_trait]
impl Provider for SuccessProvider {
    fn id(&self) -> &str {
        "success"
    }
    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Config("not used".to_string()))
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![self.model_info("good-model")])
    }
    fn model_info(&self, model: &str) -> ModelInfo {
        ModelInfo {
            route: ModelRoute::new("success", model),
            display_name: "Good Model".to_string(),
            context_window: Some(64_000),
            supports_reasoning: true,
            supports_vision: false,
            supported_efforts: None,
            pricing: None,
            ..Default::default()
        }
    }
}

#[tokio::test]
async fn test_list_all_models_skips_errors() {
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(FailingProvider));
    reg.insert(Arc::new(SuccessProvider));

    let all = reg.list_all_models().await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].route.model, "good-model");
}

#[test]
fn test_anthropic_api_key_provider_builds() {
    let mut providers = BTreeMap::new();
    providers.insert(
        "claude-api".to_string(),
        ProviderConfig {
            kind: ProviderKind::Anthropic,
            base_url: "https://api.anthropic.com/v1".to_string(),
            api_key: Some("sk-ant-api03-test".to_string()),
            ..ProviderConfig::default()
        },
    );
    let cfg = Config {
        providers,
        ..Config::default()
    };
    let registry = ProviderRegistry::from_config_with_store(&cfg, &BTreeMap::new(), None)
        .expect("an anthropic entry with an API key must build");
    assert!(registry.get("claude-api").is_some());
}

#[test]
fn test_anthropic_builtin_is_synthesized_from_a_stored_api_key() {
    let temp_dir = tempfile::tempdir().unwrap();
    let mut store = AuthStore::new_empty(temp_dir.path().join("auth.json"));
    store.upsert(
        "anthropic",
        Account {
            label: "anthropic-api-key".to_string(),
            kind: "api_key".to_string(),
            access: "sk-ant-api03-test".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );
    let mut providers = BTreeMap::new();
    synthesize_builtin_providers(&mut providers, &store);
    let entry = providers.get("anthropic").expect("anthropic synthesized");
    assert_eq!(entry.kind, ProviderKind::Anthropic);
    assert_eq!(entry.base_url, "https://api.anthropic.com/v1");
    assert_eq!(entry.api_key_env.as_deref(), Some("ANTHROPIC_API_KEY"));
}

#[test]
fn test_config_entry_overrides_builtin_and_api_key_login_synthesizes() {
    let temp_dir = tempfile::tempdir().unwrap();
    let mut store = AuthStore::new_empty(temp_dir.path().join("auth.json"));
    for id in ["zai", "zai-coding", "kimi-code", "opencode-go", "gemini"] {
        store.upsert(
            id,
            Account {
                label: format!("{id}-1"),
                kind: "api_key".to_string(),
                access: "key".to_string(),
                refresh: None,
                expires_at: None,
                email: None,
                extra: serde_json::Map::new(),
            },
        );
    }
    let mut providers = BTreeMap::new();
    providers.insert(
        "zai".to_string(),
        ProviderConfig {
            base_url: "https://proxy.example.test/zai".to_string(),
            ..ProviderConfig::default()
        },
    );
    synthesize_builtin_providers(&mut providers, &store);
    assert_eq!(providers["zai"].base_url, "https://proxy.example.test/zai");
    assert_eq!(
        providers["zai-coding"].base_url,
        "https://api.z.ai/api/coding/paas/v4"
    );
    assert_eq!(
        providers["kimi-code"].base_url,
        "https://api.kimi.com/coding/v1"
    );
    assert_eq!(
        providers["opencode-go"].base_url,
        "https://opencode.ai/zen/go/v1"
    );
    assert!(providers.contains_key("gemini"));
}

#[tokio::test]
async fn test_resolve_does_not_touch_auth_file_when_token_is_fresh() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let path = temp_dir.path().join("auth.json");
    let mut store = AuthStore::new_empty(&path);
    store.upsert(
        "moonshot",
        Account {
            label: "moonshot-1".to_string(),
            kind: "oauth".to_string(),
            access: "tok".to_string(),
            refresh: Some("r".to_string()),
            expires_at: Some(i64::MAX / 4),
            email: None,
            extra: serde_json::Map::new(),
        },
    );
    store.save().expect("save");

    let reg = ProviderRegistry::from_config_with_store(
        &Config::default(),
        &BTreeMap::new(),
        Some(&store),
    )
    .expect("registry");
    let route = ModelRoute::new("moonshot", "kimi-k3");
    // Remove the file: a fresh cached token must not need it at all.
    let content = std::fs::read_to_string(&path).expect("read");
    std::fs::remove_file(&path).expect("rm");
    for _ in 0..1000 {
        reg.resolve(&route).await.expect("resolve");
    }
    assert!(!path.exists(), "resolve must not rewrite auth.json");
    std::fs::write(&path, content).expect("restore");
}

#[tokio::test]
async fn test_login_rebuild_invalidates_cached_token() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let path = temp_dir.path().join("auth.json");
    let mut store = AuthStore::new_empty(&path);
    let account = |access: &str| Account {
        label: "moonshot-1".to_string(),
        kind: "oauth".to_string(),
        access: access.to_string(),
        refresh: None,
        expires_at: None,
        email: None,
        extra: serde_json::Map::new(),
    };
    store.upsert("moonshot", account("old"));
    store.save().expect("save");
    let reg = ProviderRegistry::from_config_with_store(
        &Config::default(),
        &BTreeMap::new(),
        Some(&store),
    )
    .expect("registry");
    let route = ModelRoute::new("moonshot", "kimi-k3");
    reg.resolve(&route).await.expect("resolve");

    store.upsert("moonshot", account("new"));
    store.save().expect("save");
    reg.rebuild_provider_from_store("moonshot", &store)
        .expect("rebuild");
    reg.resolve(&route).await.expect("resolve");
    let current = reg
        .store_providers
        .read()
        .expect("lock")
        .get("moonshot")
        .cloned();
    assert_eq!(current.as_deref(), Some("new"));
}

/// The model lists come out filled from the reference catalog's copy: a
/// gateway gets the window, the dial and the score but no borrowed price, the
/// vendor's own provider gets its price too.
#[tokio::test]
async fn list_all_models_fills_from_the_reference_catalog() {
    let bare = |provider: &str, id: &str| ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: pled_harness_types::prettify_model_name(id),
        ..Default::default()
    };
    let gateway = crate::MockProvider::new("bubna");
    gateway.set_models(vec![
        bare("bubna", "openai/gpt-5.5"),
        bare("bubna", "local-thing"),
    ]);
    let vendor = crate::MockProvider::new("openai-api");
    vendor.set_models(vec![bare("openai-api", "gpt-5.5")]);
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(gateway));
    reg.insert(Arc::new(vendor));

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("reference.json.zst");
    std::fs::write(
        &path,
        r#"{"openai":{"models":{"gpt-5.5":{"name":"GPT-5.5","int":38.4,"reasoning":true,
            "reasoning_options":[{"type":"effort","values":["none","low","medium","high","xhigh"]}],
            "limit":{"context":1050000,"output":128000},"cost":{"input":5,"output":30}}}}}"#,
    )
    .expect("write");
    // Fresh on disk, so nothing is fetched from this unroutable address.
    let reference = reg.reference();
    reference
        .enable(
            "http://127.0.0.1:9/never",
            path,
            std::time::Duration::from_secs(86_400),
            None,
        )
        .expect("enable");
    reference.ensure().await;
    assert!(reference.in_flight().is_none());

    let all = reg.list_all_models().await;
    let find = |provider: &str, id: &str| {
        all.iter()
            .find(|m| m.route.provider == provider && m.route.model == id)
            .cloned()
            .expect("listed")
    };
    let via_gateway = find("bubna", "openai/gpt-5.5");
    assert_eq!(via_gateway.display_name, "GPT-5.5");
    assert_eq!(via_gateway.context_window, Some(1_050_000));
    assert_eq!(via_gateway.intelligence, Some(38.4));
    assert_eq!(
        via_gateway.tokens_per_sec,
        Some(91.5),
        "the live row scores no speed; the bundled table does"
    );
    assert_eq!(
        via_gateway.supported_efforts.as_ref().map(Vec::len),
        Some(4)
    );
    assert_eq!(via_gateway.pricing, None);
    let first_party = find("openai-api", "gpt-5.5");
    assert_eq!(first_party.pricing.map(|p| p.output_per_m), Some(30.0));
    assert_eq!(reg.route_pricing(&via_gateway.route), None);
    assert_eq!(
        reg.route_pricing(&ModelRoute::new("openai-api", "gpt-5.5:free")),
        None,
        "an unlisted free variant cannot borrow the plain model's paid rate"
    );
    assert_eq!(
        reg.route_pricing(&first_party.route),
        Some((
            pled_harness_types::PriceKind::Api,
            first_party.pricing.unwrap()
        ))
    );
    let unknown = find("bubna", "local-thing");
    assert_eq!(unknown.context_window, None, "unknown stays unknown");
}

/// One window per model, whoever asks: a per-model `/models` value beats the
/// reference catalog, which beats the provider-wide `context_window` (the
/// fallback for a model nobody knows). The picker's rows and the lookup
/// compaction and the context gauge use agree.
#[tokio::test]
async fn one_context_window_for_the_picker_and_compaction() {
    let mut providers = BTreeMap::new();
    providers.insert(
        "bubna".to_string(),
        ProviderConfig {
            kind: ProviderKind::OpenAi,
            base_url: "http://127.0.0.1:9/v1".to_string(),
            catalog: false,
            context_window: Some(131_072),
            ..Default::default()
        },
    );
    let cfg = Config {
        providers,
        ..Config::default()
    };
    let reg = offline_registry(&cfg);
    let row = |id: &str, window: Option<u32>| ModelInfo {
        route: ModelRoute::new("bubna", id),
        display_name: pled_harness_types::prettify_model_name(id),
        context_window: window,
        ..Default::default()
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    // What `/models` said: a bare opus, an unknown id, a stated gpt-5.5.
    reg.catalog_cache().seed_memory_cache(
        "bubna",
        now,
        vec![
            row("anthropic/claude-opus-5-5", None),
            row("local-thing", None),
            row("openai/gpt-5.5", Some(400_000)),
        ],
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("reference.json.zst");
    std::fs::write(
        &path,
        r#"{"anthropic":{"models":{"claude-opus-5-5":{"name":"Claude Opus 5.5","limit":{"context":1000000}}}},
            "openai":{"models":{"gpt-5.5":{"name":"GPT-5.5","limit":{"context":1050000}}}}}"#,
    )
    .expect("write");
    let reference = reg.reference();
    reference
        .enable(
            "http://127.0.0.1:9/never",
            path,
            std::time::Duration::from_secs(86_400),
            None,
        )
        .expect("enable");
    reference.ensure().await;

    let listed = reg.list_all_models().await;
    for (id, want) in [
        ("anthropic/claude-opus-5-5", 1_000_000),
        ("local-thing", 131_072),
        ("openai/gpt-5.5", 400_000),
    ] {
        let route = ModelRoute::new("bubna", id);
        assert_eq!(reg.context_window(&route), Some(want), "{id}");
        let row = listed.iter().find(|m| m.route == route).expect("listed");
        assert_eq!(row.context_window, Some(want), "{id} in the picker");
    }
}

#[test]
fn context_overflow_caps_only_the_serving_route_for_picker_and_compaction() {
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(crate::MockProvider::new("mock")));
    let route = ModelRoute::new("mock", "narrow");
    let other = ModelRoute::new("mock", "other");
    reg.limit_context_window(&route, 16_384);
    reg.limit_context_window(&route, 64_000);
    reg.measured_speeds().set("mock", "narrow", 42.0);
    assert_eq!(reg.context_window(&route), Some(16_384));
    assert_eq!(reg.context_window(&other), Some(32_000));
    let mut rows = [reg.get("mock").unwrap().model_info("narrow")];
    reg.enrich_models(&mut rows);
    assert_eq!(rows[0].context_window, Some(16_384));
    assert_eq!(rows[0].measured_tps, Some(42.0));
    reg.insert(Arc::new(crate::MockProvider::new("mock")));
    assert_eq!(reg.context_window(&route), Some(32_000), "new endpoint");
}

/// A custom provider on a plan endpoint (the owner's `Qwen` on the Qwen Token
/// Plan): the picker row and the registry lookup that compaction and the
/// context gauge use give the reference catalog's window, a window the
/// provider's `/models` states still wins, and the price is the sibling API
/// host's, marked as a reference.
#[tokio::test]
async fn a_custom_provider_on_a_plan_host_agrees_with_the_picker() {
    let mut providers = BTreeMap::new();
    providers.insert(
        "Qwen".to_string(),
        ProviderConfig {
            kind: ProviderKind::OpenAi,
            base_url: "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1".to_string(),
            catalog: false,
            ..Default::default()
        },
    );
    let cfg = Config {
        providers,
        ..Config::default()
    };
    let reg = offline_registry(&cfg);
    let row = |id: &str, window: Option<u32>| ModelInfo {
        route: ModelRoute::new("Qwen", id),
        display_name: pled_harness_types::prettify_model_name(id),
        context_window: window,
        ..Default::default()
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    reg.catalog_cache().seed_memory_cache(
        "Qwen",
        now,
        vec![row("glm-5.4", None), row("qwen3.7-plus", Some(262_144))],
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("reference.json.zst");
    std::fs::write(
        &path,
        r#"{"alibaba-token-plan":{"models":{
              "glm-5.4":{"limit":{"context":1048576},"cost":{"input":0,"output":0}},
              "qwen3.7-plus":{"limit":{"context":1000000},"cost":{"input":0,"output":0}}}},
            "alibaba":{"models":{
              "glm-5.4":{"limit":{"context":202752},"cost":{"input":1.5,"output":4.5}},
              "qwen3.7-plus":{"limit":{"context":1000000},"cost":{"input":0.5,"output":2}}}}}"#,
    )
    .expect("write");
    let reference = reg.reference();
    reference
        .enable(
            "http://127.0.0.1:9/never",
            path,
            std::time::Duration::from_secs(86_400),
            None,
        )
        .expect("enable");
    // Before the catalog is in memory the lookup knows nothing.
    assert_eq!(
        reg.context_window(&ModelRoute::new("Qwen", "glm-5.4")),
        None
    );
    reference.ensure().await;

    let listed = reg.list_all_models().await;
    for (id, want) in [("glm-5.4", 1_048_576), ("qwen3.7-plus", 262_144)] {
        let route = ModelRoute::new("Qwen", id);
        assert_eq!(reg.context_window(&route), Some(want), "{id}");
        let listed = listed.iter().find(|m| m.route == route).expect("listed");
        assert_eq!(listed.context_window, Some(want), "{id} in the picker");
    }
    let glm = listed
        .iter()
        .find(|m| m.route.model == "glm-5.4")
        .expect("listed");
    assert_eq!(glm.pricing.map(|p| p.input_per_m), Some(1.5));
    assert_eq!(glm.price_kind, pled_harness_types::PriceKind::PlanReference);
    assert_eq!(
        reg.route_pricing(&glm.route),
        Some((
            pled_harness_types::PriceKind::PlanReference,
            glm.pricing.unwrap()
        ))
    );
}

#[tokio::test]
async fn default_route_and_selection_skip_embedding_models() {
    use pled_harness_types::ModelKind;

    let mut cfg = Config::default();
    cfg.provider.default = Some("p/text-embedding-3-small".to_string());
    cfg.providers.insert(
        "embed-first".to_string(),
        ProviderConfig {
            base_url: "https://example.com/v1".to_string(),
            default_model: Some("qwen3-embedding-8b".to_string()),
            ..ProviderConfig::default()
        },
    );
    cfg.providers.insert(
        "chat-second".to_string(),
        ProviderConfig {
            base_url: "https://example.com/v1".to_string(),
            default_model: Some("gpt-5.5".to_string()),
            ..ProviderConfig::default()
        },
    );
    assert_eq!(
        crate::registry::resolve_default_route(&cfg),
        Some(ModelRoute::new("chat-second", "gpt-5.5"))
    );

    let mut reg = ProviderRegistry::empty();
    let mock = Arc::new(crate::MockProvider::new("mock"));
    mock.set_models(vec![
        ModelInfo {
            route: ModelRoute::new("mock", "qwen3-embedding-8b"),
            display_name: "Qwen3 Embedding 8B".to_string(),
            kind: ModelKind::Embedding,
            ..Default::default()
        },
        ModelInfo {
            route: ModelRoute::new("mock", "text-embedding-3-small"),
            display_name: "Text Embedding 3 Small".to_string(),
            kind: ModelKind::Embedding,
            ..Default::default()
        },
        ModelInfo {
            route: ModelRoute::new("mock", "gpt-5.5"),
            display_name: "GPT-5.5".to_string(),
            kind: ModelKind::Chat,
            ..Default::default()
        },
    ]);
    reg.insert(mock);

    reg.set_default_route(Some(ModelRoute::new("mock", "text-embedding-3-small")));
    assert_eq!(
        reg.default_route(),
        None,
        "set_default_route must reject non-chat models"
    );
    assert_eq!(
        reg.default_chat_route(Some("mock")).await,
        Some(ModelRoute::new("mock", "gpt-5.5"))
    );
    assert_eq!(
        reg.default_chat_route(None).await,
        Some(ModelRoute::new("mock", "gpt-5.5"))
    );
}

#[test]
fn an_offline_registry_holds_only_what_was_inserted_and_survives_reloads() {
    let mut reg = ProviderRegistry::offline();
    reg.insert(Arc::new(crate::MockProvider::new("mock")));
    assert_eq!(reg.ids(), vec!["mock".to_string()]);

    // A reload (the daemon does one per attach) would synthesize OpenCode Zen and the loop
    // transports in a config-driven registry.
    let report = reg
        .reload(&Config::default(), &BTreeMap::new(), None)
        .expect("reload");
    assert!(report.is_noop(), "{report:?}");
    assert_eq!(reg.ids(), vec!["mock".to_string()]);
    assert!(reg.get("opencode").is_none());
}

#[test]
fn route_supported_efforts_reads_learned_ladder() {
    use pled_harness_types::{Effort, ModelKind};

    let mut reg = ProviderRegistry::offline();
    let mock = Arc::new(crate::MockProvider::new("mock-efforts"));
    mock.set_models(vec![ModelInfo {
        route: ModelRoute::new("mock-efforts", "deepseek-v4.1-flash-test"),
        display_name: "DeepSeek Test".to_string(),
        supports_reasoning: true,
        supported_efforts: None,
        kind: ModelKind::Chat,
        ..Default::default()
    }]);
    reg.insert(mock);

    let route = ModelRoute::new("mock-efforts", "deepseek-v4.1-flash-test");
    assert_eq!(reg.route_supported_efforts(&route), None);

    crate::learned_efforts::global().record(
        "mock-efforts",
        "deepseek-v4.1-flash-test",
        vec![Effort::Low, Effort::High, Effort::Max],
    );
    assert_eq!(
        reg.route_supported_efforts(&route),
        Some(vec![Effort::Low, Effort::High, Effort::Max])
    );
}

#[test]
fn observe_context_window_overrides_catalog_until_provider_replaced() {
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(crate::MockProvider::new("antigravity")));
    let route = ModelRoute::new("antigravity", "gemini-pro-orchestrator");
    assert_eq!(reg.context_window(&route), Some(32_000));

    reg.observe_context_window(&route, 0);
    assert_eq!(reg.context_window(&route), Some(32_000));

    reg.observe_context_window(&route, 1_048_576);
    assert_eq!(reg.context_window(&route), Some(1_048_576));

    let mut rows = [reg
        .get("antigravity")
        .unwrap()
        .model_info("gemini-pro-orchestrator")];
    reg.enrich_models(&mut rows);
    assert_eq!(rows[0].context_window, Some(1_048_576));

    reg.limit_context_window(&route, 262_144);
    assert_eq!(reg.context_window(&route), Some(262_144));

    reg.insert(Arc::new(crate::MockProvider::new("antigravity")));
    assert_eq!(reg.context_window(&route), Some(32_000));
}

#[tokio::test]
async fn resolve_media_route_picks_explicit_default_and_builtin_models() {
    use pled_harness_types::media::MediaKind;
    let mut cfg = Config::default();
    cfg.providers.insert(
        "alibaba-token-plan".to_string(),
        crate::find_builtin("alibaba-token-plan")
            .expect("builtin")
            .to_config(),
    );
    let mut keys = BTreeMap::new();
    keys.insert(
        "alibaba-token-plan".to_string(),
        Some("sk-qwen".to_string()),
    );
    let reg = ProviderRegistry::from_config_with_store(&cfg, &keys, None).expect("registry");

    let explicit = reg
        .resolve_media_route(
            MediaKind::Image,
            Some("alibaba-token-plan/wan2.7-image"),
            None,
        )
        .await
        .expect("explicit image");
    assert_eq!(
        explicit.route,
        ModelRoute::new("alibaba-token-plan", "wan2.7-image")
    );

    let configured = reg
        .resolve_media_route(
            MediaKind::Video,
            None,
            Some("alibaba-token-plan/wan3.0-video"),
        )
        .await
        .expect("configured video");
    assert_eq!(
        configured.route,
        ModelRoute::new("alibaba-token-plan", "wan3.0-video")
    );

    let err = reg
        .resolve_media_route(MediaKind::Image, Some("opencode/glm-5"), None)
        .await;
    assert!(matches!(err, Err(ProviderError::Config(_))));

    let unknown = reg
        .resolve_media_route(MediaKind::Image, Some("invalid-provider/foo"), None)
        .await
        .err()
        .expect("unknown provider must fail");
    assert!(
        matches!(unknown, ProviderError::Config(ref msg) if msg.contains("unknown image provider 'invalid-provider'")),
        "unexpected error: {unknown:?}"
    );

    let unconfigured = reg
        .resolve_media_route(MediaKind::Image, Some("deepseek/deepseek-v4-pro"), None)
        .await
        .err()
        .expect("unconfigured builtin provider must fail");
    assert!(
        matches!(unconfigured, ProviderError::Config(ref msg) if msg.contains("unknown image provider 'deepseek'")),
        "unexpected error: {unconfigured:?}"
    );

    for bad in ["/foo", "foo/"] {
        let bad_err = reg
            .resolve_media_route(MediaKind::Image, Some(bad), None)
            .await
            .err()
            .expect("malformed route must fail");
        assert!(
            matches!(bad_err, ProviderError::Config(ref msg) if msg.contains("invalid image model")),
            "for {bad:?}, got {bad_err:?}"
        );
    }

    let bare = reg
        .resolve_media_route(MediaKind::Image, Some("wan2.7-image"), None)
        .await
        .expect("bare model falls back");
    assert_eq!(
        bare.route,
        ModelRoute::new("alibaba-token-plan", "wan2.7-image")
    );
}

#[test]
fn resolve_default_route_handles_auth_store_builtin_provider() {
    let mut cfg = Config::default();
    cfg.provider.default = Some("alibaba-token-plan/qwen4-max".to_string());
    let mut store = AuthStore::new_empty(std::path::PathBuf::from("test"));
    store.upsert(
        "alibaba-token-plan",
        Account {
            label: "api-key".to_string(),
            kind: "api_key".to_string(),
            access: "sk-test".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );
    let reg = ProviderRegistry::from_config_with_store(&cfg, &BTreeMap::new(), Some(&store))
        .expect("registry builds");
    assert_eq!(
        reg.default_route(),
        Some(ModelRoute::new("alibaba-token-plan", "qwen4-max"))
    );
}
