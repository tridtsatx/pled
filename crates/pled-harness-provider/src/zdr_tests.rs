use pled_harness_types::{ModelInfo, ProviderDialect};
use serde_json::{Map, Value};

use super::*;

fn facts<'a>(id: &'a str, base_url: &'a str) -> ProviderFacts<'a> {
    ProviderFacts {
        id,
        dialect: ProviderDialect::OpenAiCompatible,
        base_url,
        manual: None,
        loop_transport: false,
        zdr_only: false,
    }
}

#[test]
fn local_servers_are_zdr_and_subscriptions_are_not() {
    assert_eq!(
        provider_zdr(&facts("ollama", "http://localhost:11434/v1")),
        Some(true)
    );
    assert_eq!(
        provider_zdr(&facts("mine", "http://127.0.0.1:8080/v1")),
        Some(true)
    );
    for id in ["devin", "antigravity", "claude-sub"] {
        assert_eq!(provider_zdr(&facts(id, "")), Some(false), "{id}");
    }
    for dialect in [ProviderDialect::Codex, ProviderDialect::Devin] {
        let mut login = facts("renamed", "http://localhost:9000");
        login.dialect = dialect;
        login.manual = Some(true);
        assert_eq!(provider_zdr(&login), Some(false));
    }
    assert_eq!(
        provider_zdr(&facts(
            "alibaba-token-plan",
            "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1"
        )),
        Some(false)
    );
    let mut cli = facts("anything", "");
    cli.loop_transport = true;
    assert_eq!(provider_zdr(&cli), Some(false));
}

#[test]
fn a_metered_api_is_unknown_until_flagged() {
    let mut deepseek = facts("deepseek", "https://api.deepseek.com");
    assert_eq!(provider_zdr(&deepseek), None);
    deepseek.manual = Some(true);
    assert_eq!(provider_zdr(&deepseek), Some(true));
}

#[test]
fn openrouter_is_zdr_only_while_the_switch_routes_it() {
    let mut router = facts("openrouter", "https://openrouter.ai/api/v1");
    assert_eq!(provider_zdr(&router), None);
    router.zdr_only = true;
    assert_eq!(provider_zdr(&router), Some(true));

    let mut body = Map::new();
    route_zdr_only(&mut body, "https://openrouter.ai/api/v1", true);
    assert_eq!(body["provider"]["zdr"], Value::Bool(true));
    let mut off = Map::new();
    route_zdr_only(&mut off, "https://openrouter.ai/api/v1", false);
    route_zdr_only(&mut off, "https://api.deepseek.com", true);
    assert!(off.is_empty());
}

#[test]
fn transport_and_plan_cannot_be_overridden_by_a_pin_or_catalog() {
    for (id, url) in [
        ("devin", ""),
        ("claude-sub", "http://localhost"),
        ("antigravity", ""),
        ("openai", "https://api.openai.com/v1"),
        ("alibaba-token-plan", ""),
        ("custom", "https://api.z.ai/api/coding/paas/v4"),
        ("zai", "https://api.z.ai/api/coding/paas/v4"),
    ] {
        let mut provider = facts(id, url);
        provider.manual = Some(true);
        assert_eq!(provider_zdr(&provider), Some(false), "{id}");
        for pin in [None, Some(true)] {
            let mut row = ModelInfo::default();
            row.privacy.zdr = Some(true);
            apply(&mut row, &provider, pin);
            assert_eq!(row.privacy.zdr, Some(false), "{id}");
        }
    }
}

#[test]
fn an_api_pin_beats_its_catalog_then_provider_but_opencode_uses_go_policy() {
    for (id, url, pinned, catalog, expected) in [
        ("api", "https://api.example", None, Some(false), Some(false)),
        (
            "api",
            "https://api.example",
            Some(true),
            Some(false),
            Some(true),
        ),
        (
            "api",
            "https://api.example",
            Some(false),
            Some(true),
            Some(false),
        ),
        ("opencode-go", "", Some(true), Some(false), Some(false)),
        ("opencode-zen", "", Some(false), Some(true), Some(true)),
        ("opencode", "", Some(true), None, None),
        (
            "custom",
            "https://opencode.ai/zen/go/v1",
            None,
            Some(true),
            Some(true),
        ),
        (
            "custom",
            "http://[::1]:11434",
            Some(false),
            Some(false),
            Some(true),
        ),
        (
            "openrouter",
            "https://openrouter.ai/api/v1",
            Some(true),
            Some(true),
            None,
        ),
    ] {
        let mut provider = facts(id, url);
        provider.manual = Some(true);
        let mut row = ModelInfo::default();
        row.privacy.zdr = catalog;
        apply(&mut row, &provider, pinned);
        assert_eq!(row.privacy.zdr, expected, "{id} {url}");
    }
}
