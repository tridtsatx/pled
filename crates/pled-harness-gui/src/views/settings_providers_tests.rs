use super::*;

#[test]
fn configured_api_cards_are_not_hidden_by_a_partial_daemon_list() {
    let mut config = pled_harness_types::Config::default();
    config.providers.insert(
        "gateway".into(),
        pled_harness_types::ProviderConfig {
            base_url: "https://gateway.test/v1".into(),
            ..Default::default()
        },
    );
    let daemon = vec![ProviderAuthInfo {
        id: "anthropic".into(),
        display_name: "Anthropic".into(),
        auth_kind: "api_key".into(),
        detail: String::new(),
        recommended: false,
        state: AuthState::NotConfigured,
        accounts: Vec::new(),
        active: None,
    }];
    let rows = provider_rows(&config, &daemon);
    let gateway = rows.iter().find(|row| row.id == "gateway").unwrap();
    assert_eq!(gateway.auth_kind, "api_key");
    assert_eq!(gateway.action, ProviderRowAction::SignedIn);
    assert!(rows.iter().any(|row| row.id == "anthropic"));
}

#[test]
fn builtin_overlays_keep_their_auth_kind_without_a_daemon_reply() {
    let mut config = pled_harness_types::Config::default();
    for id in ["anthropic", "openai", "ollama", "claude-sub"] {
        config
            .providers
            .insert(id.into(), pled_harness_types::ProviderConfig::default());
    }
    let rows = provider_rows(&config, &[]);
    assert_eq!(
        rows.iter()
            .find(|row| row.id == "anthropic")
            .unwrap()
            .auth_kind,
        "api_key"
    );
    assert_eq!(
        rows.iter()
            .find(|row| row.id == "openai")
            .unwrap()
            .auth_kind,
        "oauth"
    );
    assert_eq!(
        rows.iter().find(|row| row.id == "ollama").unwrap().action,
        ProviderRowAction::LocalNoSignIn
    );
    assert_eq!(
        rows.iter()
            .find(|row| row.id == "claude-sub")
            .unwrap()
            .action,
        ProviderRowAction::ExternalCli
    );
}
