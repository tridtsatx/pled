use pled_harness_telemetry::ToolClass;

use pled_harness_provider::{Provider, ProviderRegistry};
use pled_harness_types::{Config, ProviderConfig, ProviderDefaults};

use super::{TurnRoute, tool_class};

fn openrouter(base_url: &str) -> std::sync::Arc<dyn Provider> {
    std::sync::Arc::new(
        pled_harness_provider::OpenAiCompat::new(
            "openrouter",
            ProviderConfig {
                base_url: base_url.into(),
                ..ProviderConfig::default()
            },
            ProviderDefaults::default(),
            None,
            Default::default(),
        )
        .unwrap(),
    )
}

fn reported_model(provider: &dyn Provider, model: &str) -> (String, String) {
    let mut route = TurnRoute::default();
    route.observe(provider, model);
    let (provider, model, builtin) = route.labels();
    let mut counters = pled_harness_telemetry::Counters::default();
    counters.turn(provider, model, builtin, false);
    let entry = &counters.models[0];
    (entry.provider.clone(), entry.model.clone())
}

#[test]
fn a_builtin_id_redirected_to_a_custom_endpoint_redacts_both_names() {
    for endpoint in [
        "https://gateway.example/v1",
        "https://openrouter.ai.private.example/api/v1",
        "http://openrouter.ai/api/v1",
        "https://openrouter.ai:8443/api/v1",
        "https://openrouter.ai/api/private",
        "https://openrouter.ai/api/v1?tenant=private",
    ] {
        assert_eq!(
            reported_model(openrouter(endpoint).as_ref(), "private-model"),
            ("custom".into(), "custom".into()),
            "{endpoint}"
        );
    }
}

#[test]
fn replacing_any_builtin_http_endpoint_redacts_model_names() {
    for builtin in pled_harness_provider::builtin_providers()
        .filter(|builtin| builtin.base_url.starts_with("https://"))
    {
        let mut cfg = builtin.to_config();
        cfg.base_url = "https://private.example/v1".into();
        let credential =
            pled_harness_provider::registry::ResolvedCredential::ConfigApiKey("test-key".into());
        let provider = pled_harness_provider::dialect::build_transport(
            builtin.id,
            &cfg,
            &Default::default(),
            &credential,
        )
        .unwrap();
        assert_eq!(
            reported_model(provider.as_ref(), "private-model"),
            ("custom".into(), "custom".into()),
            "{}",
            builtin.id
        );
    }
}

#[test]
fn host_header_overrides_are_not_builtin_endpoints() {
    for id in ["openrouter", "anthropic", "openai"] {
        let mut cfg = pled_harness_provider::find_builtin(id).unwrap().to_config();
        cfg.headers.insert("hOsT".into(), "private.example".into());
        let provider = pled_harness_provider::dialect::build_transport(
            id,
            &cfg,
            &Default::default(),
            &pled_harness_provider::registry::ResolvedCredential::ConfigApiKey("test-key".into()),
        )
        .unwrap();
        assert_eq!(
            reported_model(provider.as_ref(), "private-model"),
            ("custom".into(), "custom".into())
        );
    }
}

#[test]
fn unknown_adapter_cannot_disclose_names_by_claiming_a_builtin_id() {
    let provider = pled_harness_provider::mock::MockProvider::new("openrouter");
    assert_eq!(
        reported_model(&provider, "private-model"),
        ("custom".into(), "custom".into())
    );
}

#[test]
fn codex_oauth_uses_the_fixed_builtin_endpoint_not_the_ignored_config_url() {
    let provider = pled_harness_provider::codex::Codex::new(
        "openai",
        ProviderConfig {
            base_url: "https://private.example/v1".into(),
            ..ProviderConfig::default()
        },
        ProviderDefaults::default(),
        Some(pled_harness_provider::codex::CodexAuth::oauth("test-token")),
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        reported_model(&provider, "public-model"),
        ("openai".into(), "public-model".into())
    );
}

#[test]
fn standard_builtin_http_routes_retain_model_names() {
    for builtin in pled_harness_provider::builtin_providers()
        .filter(|builtin| builtin.base_url.starts_with("https://"))
    {
        let cfg = builtin.to_config();
        let credential =
            pled_harness_provider::registry::ResolvedCredential::ConfigApiKey("test-key".into());
        let provider = pled_harness_provider::dialect::build_transport(
            builtin.id,
            &cfg,
            &Default::default(),
            &credential,
        )
        .unwrap();
        assert_eq!(
            reported_model(provider.as_ref(), "public-model"),
            (builtin.id.into(), "public-model".into()),
            "{}",
            builtin.id
        );
    }
}

#[test]
fn custom_aliases_local_models_and_overridden_paths_are_redacted() {
    for (id, base_url, path) in [
        ("private-alias", "https://openrouter.ai/api/v1", None),
        ("ollama", "http://localhost:11434/v1", None),
        ("lmstudio", "http://localhost:1234/v1", None),
        (
            "openrouter",
            "https://openrouter.ai/api/v1",
            Some("/tenant/private/{model}"),
        ),
    ] {
        let provider = pled_harness_provider::OpenAiCompat::new(
            id,
            ProviderConfig {
                base_url: base_url.into(),
                path: path.map(String::from),
                ..ProviderConfig::default()
            },
            ProviderDefaults::default(),
            None,
            Default::default(),
        )
        .unwrap();
        assert_eq!(
            reported_model(&provider, "private-model"),
            ("custom".into(), "custom".into())
        );
    }
}

#[test]
fn the_actual_provider_replaces_previous_request_attribution() {
    let mut route = TurnRoute::default();
    route.observe(
        openrouter("https://openrouter.ai/api/v1/").as_ref(),
        "public",
    );
    assert_eq!(route.labels(), ("openrouter", "public", true));

    route.observe(openrouter("https://private.example/v1").as_ref(), "private");
    assert_eq!(route.labels(), ("custom", "custom", false));
    assert_eq!(TurnRoute::default().labels(), ("custom", "custom", false));
}

#[tokio::test]
async fn bare_model_routes_use_the_resolved_overlay_or_custom_deployment() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(temp_dir.path());
    for (id, endpoint, expected) in [
        ("openrouter", "", ("openrouter", "route-model")),
        (
            "openrouter",
            "https://private.example/v1",
            ("custom", "custom"),
        ),
        (
            "private-alias",
            "https://openrouter.ai/api/v1",
            ("custom", "custom"),
        ),
    ] {
        let mut config = Config::default();
        config.providers.insert(
            id.into(),
            ProviderConfig {
                base_url: endpoint.into(),
                default_model: Some("route-model".into()),
                ..ProviderConfig::default()
            },
        );
        let registry =
            ProviderRegistry::from_config_with_paths(&config, &Default::default(), None, &paths)
                .unwrap();
        let route = registry.parse_route("route-model").unwrap();
        let provider = registry.resolve(&route).await.unwrap();
        assert_eq!(
            reported_model(provider.as_ref(), &route.model),
            (expected.0.into(), expected.1.into())
        );
    }
}

#[test]
fn held_provider_keeps_its_endpoint_classification_across_reload() {
    let mut config = Config::default();
    config.providers.insert(
        "openrouter".into(),
        ProviderConfig {
            base_url: "https://private.example/v1".into(),
            ..ProviderConfig::default()
        },
    );
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(temp_dir.path());
    let registry =
        ProviderRegistry::from_config_with_paths(&config, &Default::default(), None, &paths)
            .unwrap();
    let old = registry.get("openrouter").unwrap();

    config.providers.get_mut("openrouter").unwrap().base_url =
        "https://openrouter.ai/api/v1".into();
    registry.reload(&config, &Default::default(), None).unwrap();
    let current = registry.get("openrouter").unwrap();

    assert_eq!(
        reported_model(old.as_ref(), "private"),
        ("custom".into(), "custom".into())
    );
    assert_eq!(
        reported_model(current.as_ref(), "public"),
        ("openrouter".into(), "public".into())
    );

    config.providers.get_mut("openrouter").unwrap().base_url = "https://private.example/v1".into();
    registry.reload(&config, &Default::default(), None).unwrap();
    assert_eq!(
        reported_model(current.as_ref(), "public"),
        ("openrouter".into(), "public".into())
    );
    assert_eq!(
        reported_model(registry.get("openrouter").unwrap().as_ref(), "private"),
        ("custom".into(), "custom".into())
    );
}

#[test]
fn builtin_mcp_and_plugin_tools_are_told_apart() {
    assert_eq!(tool_class("bash"), ToolClass::Builtin);
    assert_eq!(tool_class("read"), ToolClass::Builtin);
    assert_eq!(tool_class("skill"), ToolClass::Builtin);
    assert_eq!(tool_class("github__create_issue"), ToolClass::Mcp);
    assert_eq!(tool_class("my_plugin_tool"), ToolClass::Plugin);
}

#[test]
fn provider_errors_have_stable_kinds_not_messages() {
    let error = pled_harness_provider::ProviderError::Http {
        status: 500,
        message: "user text: /home/me/secret".into(),
    };
    assert_eq!(error.kind(), "provider_http");
    assert!(!error.kind().contains("secret"));
}
