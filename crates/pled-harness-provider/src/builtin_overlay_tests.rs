use std::collections::BTreeMap;

use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_types::{Config, ProviderConfig, ProviderKind};

use super::*;
use crate::registry::ProviderRegistry;

const DEVIN_URL: &str = "https://server.devin.test";

fn devin_store(dir: &tempfile::TempDir) -> AuthStore {
    let mut store = AuthStore::new_empty(dir.path().join("auth.json"));
    let mut extra = serde_json::Map::new();
    extra.insert(
        "api_server_url".to_string(),
        serde_json::Value::String(DEVIN_URL.to_string()),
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
    store
}

fn proxy_only(proxy: &str) -> ProviderConfig {
    ProviderConfig {
        proxy: Some(proxy.to_string()),
        ..ProviderConfig::default()
    }
}

#[test]
fn pinning_one_builtin_model_keeps_the_other_fallbacks_and_metadata() {
    let base = builtin_base("openrouter", None).unwrap();
    let mut expected = base.clone();
    expected.models[0].tier = Some(pled_harness_types::ModelTier::Nano);
    expected.models[0].zdr = Some(false);
    let user = ProviderConfig {
        models: vec![pled_harness_types::ModelConfig {
            id: base.models[0].id.clone(),
            tier: Some(pled_harness_types::ModelTier::Nano),
            zdr: Some(false),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(overlay(base, &user), expected);
}

#[test]
fn tier_only_openai_overlay_keeps_the_subscription_dialect() {
    let id = "openai";
    let mut providers = BTreeMap::from([(
        id.to_string(),
        ProviderConfig {
            models: vec![pled_harness_types::ModelConfig {
                id: "gpt-5.5".into(),
                tier: Some(pled_harness_types::ModelTier::Nano),
                ..Default::default()
            }],
            ..Default::default()
        },
    )]);
    apply_builtin_overlays(&mut providers, None);
    assert_eq!(
        providers[id].effective_dialect(),
        pled_harness_types::ProviderDialect::Codex
    );
    assert_eq!(
        providers[id].base_url,
        crate::find_builtin(id).unwrap().base_url
    );
    assert_eq!(
        providers[id].models[0].tier,
        Some(pled_harness_types::ModelTier::Nano)
    );
}

#[test]
fn a_proxy_only_devin_table_keeps_devin_with_the_account_url() {
    let dir = tempfile::tempdir().unwrap();
    let store = devin_store(&dir);
    let mut providers = BTreeMap::new();
    providers.insert("devin".to_string(), proxy_only("http://127.0.0.1:1180"));

    let overlays = apply_builtin_overlays(&mut providers, Some(&store));
    assert!(overlays.contains("devin"));
    let devin = &providers["devin"];
    assert_eq!(devin.kind, ProviderKind::Devin);
    assert_eq!(devin.base_url, DEVIN_URL);
    assert!(devin.catalog);
    assert_eq!(devin.proxy.as_deref(), Some("http://127.0.0.1:1180"));

    // The whole registry builds it, through the configured proxy.
    let cfg = Config {
        providers: BTreeMap::from([("devin".to_string(), proxy_only("http://127.0.0.1:1180"))]),
        ..Config::default()
    };
    let reg = ProviderRegistry::from_config_with_store(&cfg, &BTreeMap::new(), Some(&store))
        .expect("a proxy-only devin table is not a config error");
    assert!(reg.get("devin").is_some());
}

#[test]
fn an_overlay_without_its_account_is_skipped_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let empty = AuthStore::new_empty(dir.path().join("auth.json"));
    let cfg = Config {
        providers: BTreeMap::from([("devin".to_string(), proxy_only("none"))]),
        ..Config::default()
    };
    let reg = ProviderRegistry::from_config_with_store(&cfg, &BTreeMap::new(), Some(&empty))
        .expect("signed out of devin is not a config error");
    assert!(reg.get("devin").is_none());
    assert!(reg.get("opencode").is_some(), "the rest still loads");
}

#[test]
fn user_fields_win_and_empty_ones_come_from_the_builtin() {
    let user = ProviderConfig {
        proxy: Some("socks5h://127.0.0.1:1080".to_string()),
        default_model: Some("openai/gpt-5.5".to_string()),
        headers: BTreeMap::from([("X-Title".to_string(), "pled".to_string())]),
        ..ProviderConfig::default()
    };
    let mut providers = BTreeMap::from([("openrouter".to_string(), user)]);
    apply_builtin_overlays(&mut providers, None);
    let merged = &providers["openrouter"];
    assert_eq!(merged.base_url, "https://openrouter.ai/api/v1");
    assert_eq!(merged.api_key_env.as_deref(), Some("OPENROUTER_API_KEY"));
    assert!(merged.catalog);
    assert!(!merged.models.is_empty(), "the builtin fallback models");
    assert_eq!(merged.default_model.as_deref(), Some("openai/gpt-5.5"));
    assert_eq!(merged.proxy.as_deref(), Some("socks5h://127.0.0.1:1080"));
    assert_eq!(merged.headers["X-Title"], "pled");
}

#[test]
fn a_table_with_its_own_base_url_still_replaces_the_builtin() {
    let user = ProviderConfig {
        base_url: "https://gateway.example/v1".to_string(),
        ..ProviderConfig::default()
    };
    let mut providers = BTreeMap::from([("openai".to_string(), user.clone())]);
    let overlays = apply_builtin_overlays(&mut providers, None);
    assert!(overlays.is_empty());
    assert_eq!(
        providers["openai"], user,
        "kind stays the user's, not Codex"
    );

    // Ids that name no builtin are never overlays.
    let mut custom = BTreeMap::from([("my-gateway".to_string(), proxy_only("none"))]);
    assert!(apply_builtin_overlays(&mut custom, None).is_empty());
}

#[test]
fn an_explicit_kind_or_dialect_wins_over_the_builtin() {
    let user = ProviderConfig {
        kind: ProviderKind::Devin,
        ..ProviderConfig::default()
    };
    let merged = overlay(builtin_base("devin", None).unwrap(), &user);
    assert_eq!(merged.kind, ProviderKind::Devin);

    let user = ProviderConfig {
        dialect: Some(pled_harness_types::ProviderDialect::OpenAiCompatible),
        ..ProviderConfig::default()
    };
    let merged = overlay(builtin_base("openai", None).unwrap(), &user);
    assert_eq!(
        merged.kind,
        ProviderKind::OpenAi,
        "an explicit dialect keeps the user's kind"
    );
    assert_eq!(
        merged.effective_dialect(),
        pled_harness_types::ProviderDialect::OpenAiCompatible
    );
}
