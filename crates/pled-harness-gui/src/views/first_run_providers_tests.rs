//! Provider list split and readiness of the first-run onboarding input.

use std::path::PathBuf;

use pled_harness_types::{AuthState, ProviderAuthInfo};

use super::first_run::{FirstRunInput, FirstRunSelectedProvider, is_first_run_ready};
use super::first_run_input::VISIBLE_PROVIDERS;
use super::provider_auth_logic::FREE_PROVIDER_ID;

fn provider(id: &str, name: &str, kind: &str, recommended: bool) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_owned(),
        display_name: name.to_owned(),
        auth_kind: kind.to_owned(),
        detail: String::new(),
        recommended,
        state: AuthState::NotConfigured,
        accounts: Vec::new(),
        active: None,
    }
}

fn ids(options: &[super::first_run::FirstRunProviderOption]) -> Vec<&str> {
    options.iter().map(|p| p.id.as_str()).collect()
}

fn many_providers() -> Vec<ProviderAuthInfo> {
    vec![
        provider("zed", "Zed", "oauth", false),
        provider("openai", "OpenAI", "oauth", true),
        provider("mistral", "Mistral", "api_key", false),
        provider("openrouter", "OpenRouter", "api_key", true),
        provider("anthropic", "Anthropic", "api_key", true),
        provider("kimi", "Kimi", "api_key", true),
        provider("cohere", "cohere", "api_key", false),
        provider("groq", "Groq", "api_key", false),
        provider("ollama", "Ollama", "local", false),
        provider("claude-sub", "Claude", "external_cli", false),
        provider("custom", "Custom", "api_key", false),
    ]
}

#[test]
fn every_reported_provider_is_offered_none_dropped() {
    let input = FirstRunInput::from_auth_providers(&many_providers(), Vec::new(), Vec::new());
    let mut all: Vec<&str> = ids(&input.provider_options);
    all.extend(ids(&input.more_provider_options));
    for id in [
        "zed",
        "openai",
        "mistral",
        "openrouter",
        "anthropic",
        "kimi",
        "cohere",
        "groq",
        FREE_PROVIDER_ID,
        "custom",
    ] {
        assert_eq!(all.iter().filter(|p| **p == id).count(), 1, "{id}");
    }
    // Local endpoints and external CLIs have their own cards.
    assert!(!all.contains(&"ollama"));
    assert!(!all.contains(&"claude-sub"));
}

#[test]
fn recommended_come_first_and_the_rest_sit_behind_more_sorted_by_name() {
    let input = FirstRunInput::from_auth_providers(&many_providers(), Vec::new(), Vec::new());
    let visible = ids(&input.provider_options);
    // The four recommended ones, in daemon order, then the free tier, custom endpoint last.
    assert_eq!(
        visible,
        [
            "openai",
            "openrouter",
            "anthropic",
            "kimi",
            FREE_PROVIDER_ID,
            "custom"
        ]
    );
    assert_eq!(visible.len(), VISIBLE_PROVIDERS + 2);
    assert!(
        input
            .provider_options
            .last()
            .is_some_and(|p| p.is_custom_endpoint)
    );
    // Case-insensitive name order: cohere, Groq, Mistral, Zed.
    assert_eq!(
        ids(&input.more_provider_options),
        ["cohere", "groq", "mistral", "zed"]
    );
    let mistral = &input.more_provider_options[2];
    assert_eq!(mistral.label.as_ref(), "Add API key · Mistral");
}

#[test]
fn free_tier_is_pulled_out_of_the_hidden_list() {
    let mut auth = many_providers();
    auth.push(provider(FREE_PROVIDER_ID, "OpenCode", "free", false));
    let input = FirstRunInput::from_auth_providers(&auth, Vec::new(), Vec::new());
    assert!(ids(&input.provider_options).contains(&FREE_PROVIDER_ID));
    assert!(!ids(&input.more_provider_options).contains(&FREE_PROVIDER_ID));
}

#[test]
fn few_providers_leave_nothing_behind_more() {
    let auth = vec![provider("openai", "OpenAI", "oauth", true)];
    let input = FirstRunInput::from_auth_providers(&auth, Vec::new(), Vec::new());
    assert!(input.more_provider_options.is_empty());
}

#[test]
fn a_folder_is_required_and_the_provider_is_optional() {
    let mut input = FirstRunInput::default();
    assert!(!is_first_run_ready(&input));

    input.selected_folder = Some(PathBuf::from("/work/codeapp"));
    assert!(is_first_run_ready(&input), "no provider: still ready");

    input.selected_provider = Some(FirstRunSelectedProvider {
        id: "openai".to_owned(),
        name: "OpenAI".into(),
        available_models: None,
    });
    assert!(is_first_run_ready(&input));
}
