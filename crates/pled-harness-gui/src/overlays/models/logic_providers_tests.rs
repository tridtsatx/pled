use std::collections::HashSet;

use pled_harness_types::{AuthState, ModelInfo, ModelKind, ModelRoute, ProviderAuthInfo};

use super::logic::{
    CatalogSnapshot, build_catalog_snapshot, provider_usable, scope_is_listed, step_scope,
};
use super::types::{ModelPickerInput, ModelScope, ModelSort};

fn model(provider: &str, id: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: id.to_owned(),
        kind: ModelKind::Chat,
        ..ModelInfo::default()
    }
}

fn auth(id: &str, kind: &str, state: AuthState) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_owned(),
        display_name: id.to_uppercase(),
        auth_kind: kind.to_owned(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: Vec::new(),
        active: None,
    }
}

fn snapshot(input: &ModelPickerInput, scope: &ModelScope) -> CatalogSnapshot {
    build_catalog_snapshot(input, "", scope, &HashSet::new(), None, ModelSort::Provider)
}

fn listed(snap: &CatalogSnapshot) -> Vec<&str> {
    snap.providers
        .iter()
        .filter(|p| p.is_listed())
        .map(|p| p.id.as_str())
        .collect()
}

fn catalog() -> Vec<ModelInfo> {
    vec![
        model("anthropic", "opus"),
        model("claude-sub", "sonnet-sub"),
        model("antigravity", "gemini-agy"),
        model("openai", "gpt"),
        model("openai", "gpt-mini"),
        model("google", "gemini"),
    ]
}

#[test]
fn external_cli_without_status_is_not_usable() {
    assert!(!provider_usable("claude-sub", None));
    assert!(!provider_usable("antigravity", None));
    // Custom providers carry no auth record and stay usable.
    assert!(provider_usable("my-proxy", None));
    let cli = auth("claude-sub", "external_cli", AuthState::Configured);
    assert!(provider_usable("claude-sub", Some(&cli)));
    let attention = auth(
        "claude-sub",
        "external_cli",
        AuthState::NeedsAttention {
            reason: "claude auth login".to_owned(),
        },
    );
    assert!(!provider_usable("claude-sub", Some(&attention)));
}

#[test]
fn provider_order_is_catalog_order_and_survives_status_updates() {
    // Auth records arrive before the CLI probe: CLI providers have no record yet.
    let mut input = ModelPickerInput {
        models: catalog(),
        auth_providers: vec![
            auth("openai", "oauth", AuthState::Configured),
            auth("google", "oauth", AuthState::NotConfigured),
            auth("anthropic", "api_key", AuthState::Configured),
        ],
        ..ModelPickerInput::default()
    };
    let before = snapshot(&input, &ModelScope::All);
    assert_eq!(listed(&before), vec!["anthropic", "openai"]);
    assert_eq!(before.all_count, 3);

    // The probe lands (`AuthUpdated` pushes the records): Claude signed in,
    // Antigravity not. Claude is inserted in catalog position; nothing reorders.
    let claude = auth("claude-sub", "external_cli", AuthState::Configured);
    let not_signed_in = AuthState::NeedsAttention {
        reason: String::new(),
    };
    let agy = auth("antigravity", "external_cli", not_signed_in);
    input.auth_providers.extend([claude, agy]);
    let after = snapshot(&input, &ModelScope::All);
    assert_eq!(listed(&after), vec!["anthropic", "claude-sub", "openai"]);
    assert_eq!(after.all_count, 4);
    let all_ids: Vec<&str> = after.providers.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        all_ids,
        vec!["anthropic", "claude-sub", "antigravity", "openai", "google"]
    );
}

#[test]
fn all_scope_counts_exactly_the_listed_providers_models() {
    let input = ModelPickerInput {
        models: catalog(),
        auth_providers: vec![
            auth("anthropic", "api_key", AuthState::Configured),
            auth("google", "oauth", AuthState::NotConfigured),
            // Signed in, but nothing in the catalog: not listed.
            auth("lmstudio", "local", AuthState::Configured),
        ],
        ..ModelPickerInput::default()
    };
    let snap = snapshot(&input, &ModelScope::All);
    // openai has no auth record and is not a CLI transport: usable.
    assert_eq!(listed(&snap), vec!["anthropic", "openai"]);
    let listed_total: usize = snap
        .providers
        .iter()
        .filter(|p| p.is_listed())
        .map(|p| p.model_count)
        .sum();
    assert_eq!(snap.all_count, listed_total);
    assert_eq!(snap.rows.len(), snap.all_count);
    let listed_set: HashSet<&str> = listed(&snap).into_iter().collect();
    assert!(
        snap.rows
            .iter()
            .all(|r| listed_set.contains(r.model.route.provider.as_str()))
    );
}

#[test]
fn unlisted_provider_scopes_are_rejected_and_skipped_by_tab() {
    let input = ModelPickerInput {
        models: catalog(),
        auth_providers: vec![auth("google", "oauth", AuthState::NotConfigured)],
        ..ModelPickerInput::default()
    };
    let snap = snapshot(&input, &ModelScope::All);
    assert!(scope_is_listed(&ModelScope::All, &snap.providers));
    assert!(scope_is_listed(&ModelScope::Recent, &snap.providers));
    let openai = ModelScope::Provider("openai".to_owned());
    assert!(scope_is_listed(&openai, &snap.providers));
    for hidden in ["google", "claude-sub", "unknown"] {
        let scope = ModelScope::Provider(hidden.to_owned());
        assert!(!scope_is_listed(&scope, &snap.providers), "{hidden}");
    }
    // Ring: Recent, Favourites, All, anthropic, openai.
    assert_eq!(
        step_scope(&ModelScope::All, &snap.providers, 1),
        ModelScope::Provider("anthropic".to_owned())
    );
    assert_eq!(step_scope(&openai, &snap.providers, 1), ModelScope::Recent);
}
