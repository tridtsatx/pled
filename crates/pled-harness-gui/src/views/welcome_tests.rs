use std::path::PathBuf;

use pled_harness_types::{
    AuthState, Config, Effort, ModelInfo, ModelKind, ModelRoute, ProviderAuthInfo, ProviderConfig,
    SessionId, SessionMeta,
};

use super::empty_session::{
    EmptySessionInput, RecentSessionItem, derive_project_name, format_relative_age,
    format_session_subtitle,
};
use super::first_run::{
    FirstRunFolderOption, FirstRunInput, FirstRunSelectedProvider, is_first_run_ready,
};
use super::provider_auth_logic::{
    FREE_PROVIDER_ID, SignInMode, classify_sign_in_mode, count_first_run_chat_models,
    pick_first_run_chat_model,
};

#[test]
fn first_run_requires_both_provider_and_folder() {
    let mut input = FirstRunInput::default();
    assert!(!is_first_run_ready(&input));

    input.selected_provider = Some(FirstRunSelectedProvider {
        id: "anthropic".to_owned(),
        name: "Anthropic".into(),
        available_models: Some(12),
    });
    assert!(!is_first_run_ready(&input));

    input.selected_folder = Some(PathBuf::from("/work/codeapp"));
    assert!(is_first_run_ready(&input));
}

#[test]
fn first_run_from_auth_providers_picks_first_configured_provider() {
    let auth = vec![
        ProviderAuthInfo {
            id: "openai".to_owned(),
            display_name: "OpenAI".to_owned(),
            auth_kind: "api_key".to_owned(),
            detail: String::new(),
            recommended: false,
            state: AuthState::NotConfigured,
            accounts: Vec::new(),
            active: None,
        },
        ProviderAuthInfo {
            id: "anthropic".to_owned(),
            display_name: "Anthropic".to_owned(),
            auth_kind: "oauth".to_owned(),
            detail: String::new(),
            recommended: true,
            state: AuthState::Configured,
            accounts: Vec::new(),
            active: Some("me@example.com".to_owned()),
        },
    ];
    let input = FirstRunInput::from_auth_providers(
        &auth,
        vec![FirstRunFolderOption::new("/work/codeapp", true)],
        Vec::new(),
    );
    assert_eq!(
        input.selected_provider.as_ref().map(|p| p.id.as_str()),
        Some("anthropic")
    );
    assert!(
        input
            .provider_options
            .iter()
            .any(|p| p.id == "openai" && !p.is_custom_endpoint)
    );
    assert!(input.provider_options.iter().any(|p| p.is_custom_endpoint));
}

#[test]
fn first_run_clean_install_ignores_unauthenticated_local_providers() {
    let auth = vec![
        ProviderAuthInfo {
            id: "openai".to_owned(),
            display_name: "OpenAI".to_owned(),
            auth_kind: "oauth".to_owned(),
            detail: String::new(),
            recommended: true,
            state: AuthState::NotConfigured,
            accounts: Vec::new(),
            active: None,
        },
        ProviderAuthInfo {
            id: "openrouter".to_owned(),
            display_name: "OpenRouter".to_owned(),
            auth_kind: "api_key".to_owned(),
            detail: String::new(),
            recommended: true,
            state: AuthState::NotConfigured,
            accounts: Vec::new(),
            active: None,
        },
        ProviderAuthInfo {
            id: "ollama".to_owned(),
            display_name: "Ollama".to_owned(),
            auth_kind: "local".to_owned(),
            detail: String::new(),
            recommended: false,
            state: AuthState::Configured,
            accounts: Vec::new(),
            active: None,
        },
        ProviderAuthInfo {
            id: "lmstudio".to_owned(),
            display_name: "LM Studio".to_owned(),
            auth_kind: "local".to_owned(),
            detail: String::new(),
            recommended: false,
            state: AuthState::Configured,
            accounts: Vec::new(),
            active: None,
        },
    ];
    let input = FirstRunInput::from_auth_providers(
        &auth,
        vec![FirstRunFolderOption::new("/work/codeapp", true)],
        Vec::new(),
    );
    assert!(
        input.selected_provider.is_none(),
        "local providers must not auto-complete Step 1 on a clean install"
    );
    assert!(!is_first_run_ready(&input));
    assert_eq!(input.provider_options[0].id, "openai");
    assert_eq!(input.provider_options[1].id, "openrouter");
    assert!(input.provider_options.iter().any(|p| p.is_custom_endpoint));
}

#[test]
fn recent_sessions_filters_by_cwd_excludes_current_and_sorts_newest() {
    let cwd = PathBuf::from("/work/codeapp");
    let other = PathBuf::from("/work/gpui");
    let route = ModelRoute::new("anthropic", "opus-5.5");

    let mut s1 = SessionMeta::new(SessionId::from("s1"), cwd.clone(), route.clone());
    s1.name = Some("Older".to_owned());
    s1.updated_at_ms = 100_000;

    let mut s2 = SessionMeta::new(SessionId::from("s2"), cwd.clone(), route.clone());
    s2.name = Some("Newest".to_owned());
    s2.updated_at_ms = 300_000;

    let mut s3 = SessionMeta::new(SessionId::from("s3"), other, route.clone());
    s3.name = Some("Other project".to_owned());
    s3.updated_at_ms = 400_000;

    let mut s_cur = SessionMeta::new(SessionId::from("cur"), cwd.clone(), route);
    s_cur.name = Some("Current".to_owned());
    s_cur.updated_at_ms = 500_000;

    let cur_id = SessionId::from("cur");
    let recent =
        RecentSessionItem::from_metas(&[s1, s2, s3, s_cur], &cwd, Some(&cur_id), 360_000, 3);

    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].id.as_str(), "s2");
    assert_eq!(recent[0].title.as_ref(), "Newest");
    assert_eq!(recent[0].age.as_ref(), "1m");
    assert_eq!(recent[1].id.as_str(), "s1");
}

#[test]
fn empty_session_formatting_helpers_produce_expected_strings() {
    assert_eq!(
        derive_project_name(&PathBuf::from("/work/codeapp")),
        "codeapp"
    );

    let input = EmptySessionInput {
        project_name: "codeapp".into(),
        cwd: PathBuf::from("/work/codeapp"),
        git_branch: Some("feat/gui".into()),
        git_dirty: Some(false),
        model_label: "Opus 5.5".into(),
        effort: Some(Effort::High),
        ..EmptySessionInput::default()
    };
    assert_eq!(
        format_session_subtitle(&input),
        "feat/gui · clean · Opus 5.5, effort high"
    );

    assert_eq!(format_relative_age(0, 100_000), "—");
    assert_eq!(format_relative_age(90_000, 100_000), "now");
    assert_eq!(format_relative_age(1_000, 90_000_000), "yesterday");
}

fn chat_model(provider: &str, model: &str, kind: ModelKind) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        display_name: model.to_owned(),
        context_window: Some(128_000),
        supports_reasoning: false,
        supports_vision: false,
        supported_efforts: None,
        pricing: None,
        max_output: None,
        kind,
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

#[test]
fn first_run_offers_free_models_option_and_add_api_key_labels() {
    let auth = vec![
        ProviderAuthInfo {
            id: "openai".to_owned(),
            display_name: "OpenAI".to_owned(),
            auth_kind: "oauth".to_owned(),
            detail: String::new(),
            recommended: true,
            state: AuthState::NotConfigured,
            accounts: Vec::new(),
            active: None,
        },
        ProviderAuthInfo {
            id: "openrouter".to_owned(),
            display_name: "OpenRouter".to_owned(),
            auth_kind: "api_key".to_owned(),
            detail: String::new(),
            recommended: true,
            state: AuthState::NotConfigured,
            accounts: Vec::new(),
            active: None,
        },
    ];
    let input = FirstRunInput::from_auth_providers(&auth, Vec::new(), Vec::new());

    let openrouter = input
        .provider_options
        .iter()
        .find(|p| p.id == "openrouter")
        .expect("openrouter option");
    assert!(openrouter.label.starts_with("Add API key"));
    assert!(!openrouter.label.contains("Sign in with"));

    let free = input
        .provider_options
        .iter()
        .find(|p| p.id == FREE_PROVIDER_ID)
        .expect("free opencode option");
    assert_eq!(free.label.as_ref(), "Use free models");
    assert_eq!(
        classify_sign_in_mode(&free.auth_kind, &free.id),
        SignInMode::FreeProvider
    );

    let configured_free = vec![ProviderAuthInfo {
        id: FREE_PROVIDER_ID.to_owned(),
        display_name: "OpenCode Free".to_owned(),
        auth_kind: "local".to_owned(),
        detail: String::new(),
        recommended: true,
        state: AuthState::Configured,
        accounts: Vec::new(),
        active: None,
    }];
    let connected = FirstRunInput::from_auth_providers(&configured_free, Vec::new(), Vec::new());
    assert_eq!(
        connected.selected_provider.as_ref().map(|p| p.id.as_str()),
        Some(FREE_PROVIDER_ID)
    );
}

#[test]
fn pick_first_run_chat_model_uses_live_catalog_and_skips_embeddings() {
    let mut config = Config::default();
    config.provider.default = Some("opencode-go/kimi-k2.7-code".to_owned());
    config.providers.insert(
        "opencode-go".to_owned(),
        ProviderConfig {
            default_model: Some("kimi-k2.7-code".to_owned()),
            ..ProviderConfig::default()
        },
    );

    let live_models = vec![
        chat_model("opencode-go", "bge-m3", ModelKind::Embedding),
        chat_model("opencode-go", "text-embedding-3-small", ModelKind::Chat),
        chat_model("opencode-go", "glm-4.6", ModelKind::Chat),
        chat_model("opencode-zen", "zen-pro", ModelKind::Chat),
        chat_model("opencode", "opencode-free-chat", ModelKind::Chat),
    ];

    assert_eq!(count_first_run_chat_models(&live_models, "opencode-go"), 1);
    assert_eq!(
        pick_first_run_chat_model(&live_models, "opencode-go", &config),
        Some(ModelRoute::new("opencode-go", "glm-4.6"))
    );

    // Exact provider match stays on `opencode` even when `opencode-zen` is also present.
    assert_eq!(
        pick_first_run_chat_model(&live_models, "opencode", &config),
        Some(ModelRoute::new("opencode", "opencode-free-chat"))
    );

    // Never fall back to static config or other providers when a provider has no live chat models.
    let no_live_for_provider = vec![chat_model("opencode-go", "bge-m3", ModelKind::Embedding)];
    assert_eq!(
        pick_first_run_chat_model(&no_live_for_provider, "opencode-go", &config),
        None
    );
}

#[test]
fn first_run_keeps_external_cli_providers_out_of_oauth_login_buttons() {
    let auth = vec![
        ProviderAuthInfo {
            id: "claude-sub".to_owned(),
            display_name: "Claude subscription (Claude Code)".to_owned(),
            auth_kind: "external_cli".to_owned(),
            detail: "Claude Code 2.1.326 · not signed in".to_owned(),
            recommended: false,
            state: AuthState::NeedsAttention {
                reason: "claude auth login".to_owned(),
            },
            accounts: Vec::new(),
            active: None,
        },
        ProviderAuthInfo {
            id: "antigravity".to_owned(),
            display_name: "Antigravity".to_owned(),
            auth_kind: "external_cli".to_owned(),
            detail: "agy not found in PATH — Install the Antigravity CLI (`agy`) and run `agy acp --login`"
                .to_owned(),
            recommended: false,
            state: AuthState::NotConfigured,
            accounts: Vec::new(),
            active: None,
        },
    ];
    let input = FirstRunInput::from_auth_providers(&auth, Vec::new(), Vec::new());
    assert!(input.selected_provider.is_none());
    assert_eq!(input.external_cli_providers.len(), 2);
    assert!(
        !input
            .provider_options
            .iter()
            .any(|opt| opt.id == "claude-sub" || opt.id == "antigravity"),
        "external_cli providers must never appear as Request::Login buttons"
    );
}
