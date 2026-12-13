use pled_harness_types::{AuthState, ProviderAuthInfo};

use super::external_cli_auth::classify_external_cli_row;
use super::provider_auth_logic::{
    AuthSaveOutcome, ProviderAuthFormState, SecretKey, SignInMode, classify_sign_in_mode,
    validate_api_key_input, validate_custom_provider_form,
};
use super::settings_logic::{ProviderRowAction, classify_provider_row};
use crate::widgets::text_input::{
    mask_text_for_display, masked_to_raw_byte_offset, raw_to_masked_byte_offset,
};

#[test]
fn sign_in_mode_classifies_oauth_api_key_custom_and_local() {
    assert_eq!(classify_sign_in_mode("oauth", "openai"), SignInMode::OAuth);
    assert_eq!(classify_sign_in_mode("oauth", "devin"), SignInMode::OAuth);
    assert_eq!(
        classify_sign_in_mode("api_key", "opencode-go"),
        SignInMode::ApiKeyInline
    );
    assert_eq!(
        classify_sign_in_mode("api_key", "openrouter"),
        SignInMode::ApiKeyInline
    );
    assert_eq!(
        classify_sign_in_mode("api_key", "custom"),
        SignInMode::CustomForm
    );
    assert_eq!(classify_sign_in_mode("local", "ollama"), SignInMode::None);
    assert_eq!(
        classify_sign_in_mode("external_cli", "claude-sub"),
        SignInMode::ExternalCli
    );
    assert_eq!(
        classify_sign_in_mode("external_cli", "antigravity"),
        SignInMode::ExternalCli
    );
}

#[test]
fn external_cli_provider_rows_classify_status_via_label_and_hints() {
    let signed_in = ProviderAuthInfo {
        id: "claude-sub".to_owned(),
        display_name: "Claude subscription (Claude Code)".to_owned(),
        auth_kind: "external_cli".to_owned(),
        detail: "Claude Code 2.1.326 · claude.ai".to_owned(),
        recommended: false,
        state: AuthState::Configured,
        accounts: Vec::new(),
        active: None,
    };
    assert_eq!(
        classify_provider_row(&signed_in),
        ProviderRowAction::ExternalCli
    );
    let pres = classify_external_cli_row(&signed_in);
    assert_eq!(pres.via_label, "via Claude Code CLI");
    assert_eq!(pres.status_text, "Claude Code 2.1.326 · claude.ai");
    assert_eq!(pres.hint_command, None);
    assert!(pres.is_configured);

    let needs_login = ProviderAuthInfo {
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
    };
    assert_eq!(
        classify_provider_row(&needs_login),
        ProviderRowAction::ExternalCli
    );
    let pres = classify_external_cli_row(&needs_login);
    assert_eq!(pres.via_label, "via Claude Code CLI");
    assert_eq!(pres.status_text, "Claude Code 2.1.326 · not signed in");
    assert_eq!(pres.hint_command.as_deref(), Some("claude auth login"));
    assert!(pres.is_attention);
    assert!(!pres.is_configured);

    let not_installed = ProviderAuthInfo {
        id: "antigravity".to_owned(),
        display_name: "Antigravity".to_owned(),
        auth_kind: "external_cli".to_owned(),
        detail:
            "agy not found in PATH — Install the Antigravity CLI (`agy`) and run `agy acp --login`"
                .to_owned(),
        recommended: false,
        state: AuthState::NotConfigured,
        accounts: Vec::new(),
        active: None,
    };
    assert_eq!(
        classify_provider_row(&not_installed),
        ProviderRowAction::ExternalCli
    );
    let pres = classify_external_cli_row(&not_installed);
    assert_eq!(pres.via_label, "via agy CLI");
    assert_eq!(pres.status_text, "agy not found in PATH");
    assert_eq!(
        pres.hint_command.as_deref(),
        Some("Install the Antigravity CLI (`agy`) and run `agy acp --login`")
    );
    assert!(!pres.is_configured);
}

#[test]
fn secret_key_debug_never_echoes_secret() {
    let secret = SecretKey::new("sk-super-secret-value-12345");
    let formatted = format!("{secret:?}");
    assert!(!formatted.contains("sk-super-secret"));
    assert!(formatted.contains("redacted"));

    let draft = validate_custom_provider_form(
        "my-gw",
        "https://api.example.com/v1",
        "sk-super-secret-value-12345",
        "llama-3.3",
    )
    .expect("valid custom draft");
    let draft_dbg = format!("{draft:?}");
    assert!(!draft_dbg.contains("sk-super-secret"));
    assert!(draft_dbg.contains("my-gw"));
}

#[test]
fn api_key_validation_rejects_empty_and_multiline_and_trims() {
    assert!(validate_api_key_input("").is_err());
    assert!(validate_api_key_input("   \t  ").is_err());
    assert!(validate_api_key_input("sk-line1\nsk-line2").is_err());

    let ok = validate_api_key_input("  sk-valid-key-42  ").expect("trimmed key");
    assert_eq!(ok.as_str(), "sk-valid-key-42");
}

#[test]
fn custom_provider_form_validation_trims_fields() {
    assert!(validate_custom_provider_form("", "https://a.test/v1", "sk-1", "").is_err());
    assert!(validate_custom_provider_form("bad.id", "https://a.test/v1", "sk-1", "").is_err());
    assert!(validate_custom_provider_form("bad id", "https://a.test/v1", "sk-1", "").is_err());
    assert!(validate_custom_provider_form("opencode", "https://a.test/v1", "sk-1", "").is_err());
    assert!(validate_custom_provider_form("my-gw", "ftp://a.test/v1", "sk-1", "").is_err());
    assert!(validate_custom_provider_form("my-gw", "https://", "sk-1", "").is_err());
    assert!(validate_custom_provider_form("my-gw", "https://a.test/v1", "   ", "").is_err());

    let draft = validate_custom_provider_form(
        "  my_gateway-1 ",
        " https://gw.example.com/v1 ",
        " sk-secret-99 ",
        "  gpt-4o-mini ",
    )
    .expect("valid custom provider");
    assert_eq!(draft.id, "my_gateway-1");
    assert_eq!(draft.base_url, "https://gw.example.com/v1");
    assert_eq!(draft.api_key.as_ref().unwrap().as_str(), "sk-secret-99");
    assert_eq!(draft.default_model.as_deref(), Some("gpt-4o-mini"));
}

#[test]
fn key_field_state_machine_handles_open_submit_error_retry_and_close() {
    let mut state = ProviderAuthFormState::Closed;
    assert!(!state.is_open());

    // Open inline API key editor for opencode-go
    state.open_api_key("opencode-go", "OpenCode Go");
    assert!(state.is_open());
    assert!(state.is_api_key_open_for("opencode-go"));
    assert!(!state.is_api_key_open_for("openrouter"));
    assert!(!state.is_submitting());

    // Submit guards against double-submit
    assert!(state.begin_submit(None));
    assert!(state.is_submitting());
    assert!(!state.begin_submit(None));

    // Unrelated provider outcome is ignored
    assert!(!state.apply_save_outcome(&AuthSaveOutcome::Failed {
        provider: "other".to_owned(),
        message: "ignored".to_owned(),
    }));
    assert!(state.is_submitting());

    // Matching failure surfaces inline error and re-enables submission
    assert!(state.apply_save_outcome(&AuthSaveOutcome::Failed {
        provider: "opencode-go".to_owned(),
        message: "HTTP 401 unauthorized".to_owned(),
    }));
    assert!(!state.is_submitting());
    match &state {
        ProviderAuthFormState::ApiKey(form) => {
            assert_eq!(form.error.as_deref(), Some("HTTP 401 unauthorized"));
        }
        other => panic!("expected ApiKey form open with error, got {other:?}"),
    }

    // Typing clears the inline error
    assert!(state.clear_error());
    assert!(!state.clear_error());

    // Retry submit -> Saved closes the form
    assert!(state.begin_submit(None));
    assert!(state.apply_save_outcome(&AuthSaveOutcome::Saved {
        provider: "opencode-go".to_owned(),
    }));
    assert!(!state.is_open());
}

#[test]
fn custom_form_state_machine_matches_pending_provider_id() {
    let mut state = ProviderAuthFormState::Closed;
    state.open_custom(None);
    assert!(state.is_custom_open());

    assert!(state.begin_submit(Some("my-vllm".to_owned())));
    assert!(state.apply_save_outcome(&AuthSaveOutcome::Failed {
        provider: "my-vllm".to_owned(),
        message: "connection refused".to_owned(),
    }));
    match &state {
        ProviderAuthFormState::Custom(form) => {
            assert!(!form.submitting);
            assert_eq!(form.error.as_deref(), Some("connection refused"));
        }
        other => panic!("expected Custom form with error, got {other:?}"),
    }

    assert!(state.begin_submit(Some("my-vllm".to_owned())));
    assert!(state.apply_save_outcome(&AuthSaveOutcome::Saved {
        provider: "my-vllm".to_owned(),
    }));
    assert!(!state.is_open());
}

#[test]
fn masked_text_display_and_byte_offset_roundtrip() {
    let raw = "sk-abc123";
    let masked = mask_text_for_display(raw);
    assert_eq!(masked, "•••••••••");
    assert_eq!(masked.chars().count(), raw.chars().count());

    for (raw_idx, _) in raw.char_indices() {
        let m_idx = raw_to_masked_byte_offset(raw, raw_idx);
        assert_eq!(masked_to_raw_byte_offset(raw, m_idx), raw_idx);
    }
    let end_m = raw_to_masked_byte_offset(raw, raw.len());
    assert_eq!(end_m, masked.len());
    assert_eq!(masked_to_raw_byte_offset(raw, end_m), raw.len());
}

#[test]
fn external_cli_rows_carry_their_brand_icon_like_api_rows() {
    let row = |id: &str| ProviderAuthInfo {
        id: id.to_owned(),
        display_name: id.to_owned(),
        auth_kind: "external_cli".to_owned(),
        detail: String::new(),
        recommended: false,
        state: AuthState::Configured,
        accounts: Vec::new(),
        active: None,
    };
    for (id, key) in [
        ("claude-sub", "claude"),
        ("claude-code", "claude"),
        ("antigravity", "antigravity"),
        ("agy", "antigravity"),
    ] {
        let pres = classify_external_cli_row(&row(id));
        assert_eq!(pres.icon, Some(key), "{id}");
        assert_eq!(
            pres.icon,
            pled_harness_types::brand::icon_key(id, None),
            "same resolution as an API provider row"
        );
    }
    // An unknown external CLI keeps the neutral icon rather than none.
    assert_eq!(classify_external_cli_row(&row("mystery-cli")).icon, None);
}
