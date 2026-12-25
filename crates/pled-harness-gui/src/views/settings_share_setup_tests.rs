use pled_harness_setup::Defaults;
use pled_harness_types::{AuthState, Effort, ProviderAuthInfo};

use super::{share_request, shareable_rows};

fn provider(id: &str, state: AuthState, active: Option<&str>) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_owned(),
        display_name: id.to_uppercase(),
        auth_kind: "api_key".to_owned(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: active.map(str::to_owned).into_iter().collect(),
        active: active.map(str::to_owned),
    }
}

#[test]
fn only_signed_in_api_key_catalog_providers_are_offered() {
    let rows = shareable_rows(&[
        provider(
            "opencode-go",
            AuthState::Configured,
            Some("opencode-go-api-key"),
        ),
        // OAuth sign-in: personal
        provider("openai", AuthState::Configured, Some("me@example.com")),
        // key from the environment, nothing stored to export
        provider("zai", AuthState::Configured, None),
        provider("openrouter", AuthState::NotConfigured, None),
        // a config-only custom provider
        provider(
            "my-gateway",
            AuthState::Configured,
            Some("my-gateway-api-key"),
        ),
    ]);
    assert_eq!(rows, [("opencode-go".to_owned(), "OPENCODE-GO".to_owned())]);
}

#[test]
fn an_export_needs_a_choice_and_a_long_enough_passphrase() {
    let defaults = Defaults {
        model: Some("zai/glm-5".into()),
        effort: Some(Effort::High),
    };
    assert!(share_request(&[], None, false, "").is_err());

    let (options, passphrase) = share_request(&[], Some(&defaults), false, "").unwrap();
    assert!(options.providers.is_empty());
    assert_eq!(options.defaults, Some(defaults));
    assert_eq!(passphrase, None);

    let (beginner_opts, _) = share_request(&[], None, true, "").unwrap();
    assert_eq!(beginner_opts.ui.and_then(|u| u.beginner_mode), Some(true));

    let selected = ["opencode-go".to_owned()];
    let short = share_request(&selected, None, false, "1234567").unwrap_err();
    assert!(short.contains("at least 8"), "{short}");
    let (options, passphrase) = share_request(&selected, None, false, "12345678").unwrap();
    assert_eq!(options.providers, selected);
    assert_eq!(passphrase.as_deref(), Some("12345678"));
}
