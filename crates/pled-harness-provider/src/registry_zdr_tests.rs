use std::collections::BTreeMap;

use pled_harness_types::{
    Config, ModelConfig, ModelInfo, ModelRoute, ModelTier, PrivacyConfig, ProviderConfig,
};

use crate::ProviderError;
use crate::registry::ProviderRegistry;

fn provider(base_url: &str) -> ProviderConfig {
    ProviderConfig {
        base_url: base_url.to_string(),
        catalog: false,
        ..ProviderConfig::default()
    }
}

fn registry(zdr_only: bool) -> ProviderRegistry {
    let mut providers = BTreeMap::new();
    providers.insert("ollama".to_string(), provider("http://localhost:11434/v1"));
    providers.insert("deepseek".to_string(), provider("https://api.deepseek.com"));
    providers.insert(
        "flagged".to_string(),
        ProviderConfig {
            zdr: Some(true),
            ..provider("https://api.example.com/v1")
        },
    );
    providers.insert(
        "pinned".to_string(),
        ProviderConfig {
            models: vec![ModelConfig {
                id: "kept".to_string(),
                zdr: Some(true),
                tier: Some(ModelTier::Frontier),
                ..ModelConfig::default()
            }],
            ..provider("https://api.pinned.example/v1")
        },
    );
    let cfg = Config {
        providers,
        privacy: PrivacyConfig { zdr_only },
        ..Config::default()
    };
    ProviderRegistry::from_config_with_store(&cfg, &BTreeMap::new(), None).expect("registry builds")
}

#[tokio::test]
async fn zdr_only_refuses_what_is_not_known_to_be_zdr() {
    let registry = registry(true);
    for ok in ["ollama/llama", "flagged/anything", "pinned/kept"] {
        let route = registry.parse_route(ok).expect("route");
        assert!(registry.resolve(&route).await.is_ok(), "{ok}");
    }
    // Unknown policy counts as not ZDR; a model without a pin on a pinned provider too.
    for refused in ["deepseek/deepseek-v4-pro", "pinned/other"] {
        let route = registry.parse_route(refused).expect("route");
        let Err(ProviderError::Config(message)) = registry.resolve(&route).await else {
            panic!("{refused} must be refused");
        };
        assert!(message.starts_with("zdr_blocked"), "{message}");
    }
}

#[tokio::test]
async fn nothing_is_refused_while_the_switch_is_off() {
    let registry = registry(false);
    let route = registry
        .parse_route("deepseek/deepseek-v4-pro")
        .expect("route");
    assert!(registry.resolve(&route).await.is_ok());
}

#[tokio::test]
async fn direct_routes_and_catalog_agree_across_reload_even_with_conflicting_pins() {
    use pled_harness_types::ProviderDialect;

    let dir = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(dir.path());
    let mut cfg = Config::default();
    let cases = [
        ("unknown", "https://api.example", None, None, None, None),
        (
            "local",
            "http://127.0.0.1:8080",
            Some(false),
            Some(false),
            Some(false),
            Some(true),
        ),
        (
            "metered",
            "https://api.example",
            Some(true),
            None,
            Some(false),
            Some(false),
        ),
        (
            "api-pin",
            "https://api.example",
            None,
            Some(true),
            Some(false),
            Some(true),
        ),
        (
            "login",
            "https://api.example",
            Some(true),
            Some(true),
            Some(true),
            Some(false),
        ),
        (
            "zai-coding",
            "https://api.z.ai/api/coding/paas/v4",
            Some(true),
            Some(true),
            Some(true),
            Some(false),
        ),
        (
            "opencode-go",
            "https://opencode.ai/zen/go/v1",
            Some(true),
            Some(true),
            Some(false),
            Some(false),
        ),
        (
            "opencode-zen",
            "https://opencode.ai/zen/v1",
            None,
            None,
            Some(true),
            Some(true),
        ),
        (
            "openrouter",
            "https://openrouter.ai/api/v1",
            None,
            None,
            None,
            Some(true),
        ),
    ];
    for (id, url, manual, pin, _, _) in cases {
        cfg.providers.insert(
            id.into(),
            ProviderConfig {
                dialect: (id == "login").then_some(ProviderDialect::Codex),
                zdr: manual,
                models: vec![ModelConfig {
                    id: "m".into(),
                    zdr: pin,
                    ..Default::default()
                }],
                ..provider(url)
            },
        );
    }
    let reg =
        ProviderRegistry::from_config_with_paths(&cfg, &BTreeMap::new(), None, &paths).unwrap();
    for (id, _, _, _, catalog, _) in cases {
        let mut row = ModelInfo {
            route: ModelRoute::new(id, "m"),
            ..Default::default()
        };
        row.privacy.zdr = catalog;
        reg.catalog_cache()
            .seed_memory_cache(id, u64::MAX, vec![row]);
    }
    for strict in [false, true, false] {
        cfg.privacy.zdr_only = strict;
        reg.reload(&cfg, &BTreeMap::new(), None).unwrap();
        for (id, _, _, _, _, on_policy) in cases {
            let route = ModelRoute::new(id, "m");
            let policy = if id == "openrouter" && !strict {
                None
            } else {
                on_policy
            };
            let mut rows = reg.catalog_cache().get_cached_models(id).unwrap();
            reg.enrich_models(&mut rows);
            assert_eq!(rows[0].privacy.zdr, policy, "{id}");
            assert_eq!(reg.route_zdr(&route), policy, "{id}");
            match reg.resolve(&route).await {
                Ok(_) => assert!(
                    !strict || policy == Some(true),
                    "{route} escaped strict mode"
                ),
                Err(ProviderError::Config(msg)) if msg.starts_with("zdr_blocked") => {
                    assert!(
                        strict && policy != Some(true),
                        "{route} incorrectly blocked"
                    );
                }
                Err(err) => panic!("{route}: {err}"),
            }
        }
    }
}

#[tokio::test]
async fn strict_mode_checks_the_actual_fallback_before_dispatch() {
    let reg = registry(true);
    reg.configs
        .write()
        .unwrap()
        .get_mut("flagged")
        .unwrap()
        .fallbacks
        .push("deepseek".into());
    reg.providers.write().unwrap().remove("flagged");
    let route = ModelRoute::new("flagged", "m");
    assert!(matches!(reg.resolve(&route).await,
        Err(ProviderError::Config(message)) if message.starts_with("zdr_blocked") && message.contains("deepseek")));
}

#[tokio::test]
async fn saved_overrides_and_reset_reach_the_live_catalog_and_direct_request_gate() {
    let dir = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(dir.path());
    let mut cfg = Config::default();
    cfg.privacy.zdr_only = true;
    cfg.provider.allowed_models = vec!["custom/v/m".into()];
    let reg =
        ProviderRegistry::from_config_with_paths(&cfg, &BTreeMap::new(), None, &paths).unwrap();
    let route = ModelRoute::new("custom", "v/m");
    std::fs::write(paths.providers_file(), "[providers.custom]\nbase_url = 'https://example.invalid'\ncatalog = false\nmodels = [{id = 'v/m'}]\n").unwrap();
    for enabled in [true, false] {
        pled_harness_config::update_provider_overrides(
            &paths,
            "custom",
            enabled.then_some(true),
            Some(("v/m", enabled.then_some(ModelTier::Nano), None)),
        )
        .unwrap();
        cfg.providers = pled_harness_config::load(&paths).unwrap().providers;
        reg.reload(&cfg, &BTreeMap::new(), None).unwrap();
        assert_eq!(reg.resolve(&route).await.is_ok(), enabled);
        let rows = reg.list_all_models().await;
        if enabled {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].route, route);
            assert_eq!(rows[0].tier, Some(ModelTier::Nano));
            assert_eq!(rows[0].privacy.zdr, Some(true));
        } else {
            assert!(rows.is_empty());
            assert_ne!(reg.model_tier(&route), Some(ModelTier::Nano));
        }
    }
}

#[test]
fn listed_rows_carry_zdr_and_tier_and_lanes_follow_their_base() {
    let registry = registry(false);
    let row = |provider: &str, model: &str, intel: Option<f32>| ModelInfo {
        route: ModelRoute::new(provider, model),
        intelligence: intel,
        ..ModelInfo::default()
    };
    let mut rows = vec![
        row("ollama", "llama", Some(10.0)),
        row("deepseek", "gpt-6-2-sol", Some(55.0)),
        row("deepseek", "gpt-6-2-sol-priority", None),
        row("pinned", "kept", Some(5.0)),
    ];
    registry.enrich_models(&mut rows);
    assert_eq!(rows[0].privacy.zdr, Some(true));
    assert_eq!(rows[1].privacy.zdr, None);
    assert_eq!(rows[2].tier, Some(ModelTier::Frontier));
    // The user's pin beats the rating.
    assert_eq!(rows[3].tier, Some(ModelTier::Frontier));
    assert_eq!(rows[3].privacy.zdr, Some(true));
}
