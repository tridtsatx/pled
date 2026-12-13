use pled_harness_auth::store::Account;

use super::*;
use crate::{Bundle, SetupError};

const KEY: &str = "sk-zen-0123456789abcdef";

fn account(label: &str, kind: &str, access: &str) -> Account {
    Account {
        label: label.into(),
        kind: kind.into(),
        access: access.into(),
        refresh: None,
        expires_at: None,
        email: None,
        extra: serde_json::Map::new(),
    }
}

fn store(paths: &Paths) -> AuthStore {
    let mut store = AuthStore::new_empty(paths.auth_file());
    store.upsert("opencode-zen", account("zen-1", "api_key", KEY));
    // An API-key provider whose active account is somehow an OAuth one.
    store.upsert(
        "openrouter",
        account("or-oauth", "oauth", "tok-123456789012"),
    );
    store.upsert("openai", account("me@chatgpt", "oauth", "tok-abcdefghijkl"));
    store
}

fn opts(providers: &[&str]) -> CreateOptions {
    CreateOptions {
        providers: providers.iter().map(|p| (*p).to_owned()).collect(),
        ..CreateOptions::default()
    }
}

#[test]
fn exports_the_active_api_key_under_the_canonical_id() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&Paths::under(dir.path()));
    let bundle = build_bundle(&store, &opts(&["zen"])).unwrap();
    assert_eq!(bundle.providers.len(), 1);
    assert_eq!(bundle.providers[0].id, "opencode-zen");
    assert_eq!(bundle.providers[0].api_key, KEY);
}

#[test]
fn personal_sign_ins_and_missing_keys_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&Paths::under(dir.path()));
    let message = |providers: &[&str]| match build_bundle(&store, &opts(providers)) {
        Err(SetupError::Create(message)) => message,
        other => panic!("expected Create error, got {other:?}"),
    };
    assert!(message(&["openai"]).contains("OAuth and CLI sign-ins"));
    assert!(message(&["claude-sub"]).contains("OAuth and CLI sign-ins"));
    assert!(message(&["openrouter"]).contains("not an API key"));
    assert!(message(&["zai"]).contains("no API key stored for Z.AI (GLM)"));
    assert!(message(&["custom"]).contains("not an API-key provider"));
    assert!(message(&["devin"]).contains("no Devin account stored"));
}

#[test]
fn exports_devin_oauth_account_with_non_secret_extras_and_allowlist() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&Paths::under(dir.path()));
    let mut extra = serde_json::Map::new();
    extra.insert(
        "api_server_url".into(),
        serde_json::Value::String("https://server.codeium.com".into()),
    );
    extra.insert(
        "devin_webapp_host".into(),
        serde_json::Value::String("https://app.devin.ai".into()),
    );
    extra.insert(
        "devin_api_url".into(),
        serde_json::Value::String("https://api.devin.ai".into()),
    );
    // Personal / redundant fields must not be exported.
    extra.insert("name".into(), serde_json::Value::String("alice".into()));
    extra.insert(
        "session_token".into(),
        serde_json::Value::String("devin-session-token$secret123456".into()),
    );
    extra.insert(
        "imported_from".into(),
        serde_json::Value::String("/home/alice/.config/devin/credentials.toml".into()),
    );
    store.upsert(
        "devin",
        Account {
            label: "devin-1".into(),
            kind: "oauth".into(),
            access: "devin-session-token$secret123456".into(),
            refresh: None,
            expires_at: None,
            email: None,
            extra,
        },
    );

    let options = CreateOptions {
        providers: vec!["devin".into()],
        defaults: Some(Defaults {
            model: Some("devin/swe-2-1".into()),
            effort: None,
        }),
        models: Some(ModelsPolicy {
            allowed: vec!["devin/swe-2-1".into()],
        }),
        ui: None,
        accounts: Default::default(),
    };
    let bundle = build_bundle(&store, &options).unwrap();
    assert_eq!(bundle.providers.len(), 1);
    assert_eq!(bundle.providers[0].id, "devin");
    assert_eq!(
        bundle.providers[0].api_key,
        "devin-session-token$secret123456"
    );
    let extra = bundle.providers[0].extra.as_ref().expect("devin extra");
    assert_eq!(
        extra.api_server_url.as_deref(),
        Some("https://server.codeium.com")
    );
    assert_eq!(
        extra.devin_webapp_host.as_deref(),
        Some("https://app.devin.ai")
    );
    assert_eq!(extra.devin_api_url.as_deref(), Some("https://api.devin.ai"));
    assert_eq!(
        bundle.models.as_ref().map(|m| m.allowed.as_slice()),
        Some(&["devin/swe-2-1".to_owned()][..])
    );

    let text = bundle.to_toml().unwrap();
    assert!(!text.contains("alice"), "{text}");
    assert!(!text.contains("imported_from"), "{text}");
    assert_eq!(Bundle::parse(&text).unwrap(), bundle);
}

#[test]
fn create_text_reads_the_store_and_parses_back() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    paths.ensure_dirs().unwrap();
    store(&paths).save().unwrap();
    let options = CreateOptions {
        defaults: Some(Defaults {
            model: Some("opencode-zen/glm-5".into()),
            effort: None,
        }),
        // empty sections are dropped instead of written as `[ui]`
        ui: Some(UiPrefs::default()),
        ..opts(&["opencode-zen"])
    };
    let text = create_text(&paths, &options, None).unwrap();
    assert!(!text.contains("[ui]"), "{text}");
    let bundle = Bundle::parse(&text).unwrap();
    assert_eq!(bundle.providers[0].api_key, KEY);
    assert_eq!(
        bundle.defaults.unwrap().model.as_deref(),
        Some("opencode-zen/glm-5")
    );
}

#[test]
fn current_settings_skip_a_user_theme() {
    let mut config = Config::default();
    config.gui.theme = Some("my-own-theme".into());
    config.ui.show_thinking = true;
    let ui = current_ui(&config);
    assert_eq!(ui.theme, None);
    assert_eq!(ui.show_thinking, Some(true));
    config.gui.theme = Some("pled-light".into());
    assert_eq!(current_ui(&config).theme.as_deref(), Some("pled-light"));

    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    config.provider.default = Some("zai/glm-5".into());
    let defaults = current_defaults(&paths, &config);
    assert_eq!(defaults.model.as_deref(), Some("zai/glm-5"));
    assert_eq!(defaults.effort, config.provider.effort);
}

#[cfg(unix)]
#[test]
fn files_are_written_owner_only_and_not_clobbered() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DEFAULT_FILE_NAME);
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;

    write_private(&path, "one", false).unwrap();
    assert_eq!(mode(&path), 0o600);
    assert!(matches!(
        write_private(&path, "two", false),
        Err(SetupError::Write { .. })
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one");

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    write_private(&path, "three", true).unwrap();
    assert_eq!(mode(&path), 0o600);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "three");
}

#[test]
fn a_custom_provider_on_a_builtin_endpoint_is_exported_as_that_builtin() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&Paths::under(dir.path()));
    store.upsert(
        "Qwen",
        account("default", "api_key", "sk-qwen-abcdefghijkl"),
    );
    let mut config = Config::default();
    config.providers.insert(
        "Qwen".to_owned(),
        pled_harness_types::ProviderConfig {
            base_url: "https://token-plan.example/compatible-mode/v1".to_owned(),
            ..Default::default()
        },
    );
    let mut options = CreateOptions {
        providers: vec!["Qwen".to_owned(), "zen".to_owned()],
        defaults: Some(Defaults {
            model: Some("Qwen/qwen4-max".to_owned()),
            effort: None,
        }),
        models: Some(ModelsPolicy {
            allowed: vec!["Qwen/qwen4-max".to_owned(), "opencode-zen/x".to_owned()],
        }),
        ..CreateOptions::default()
    };
    let renames = export_custom_as_builtin(&mut options, &config, |url| {
        url.contains("token-plan.example")
            .then_some("alibaba-token-plan")
    });
    assert_eq!(
        renames.get("Qwen").map(String::as_str),
        Some("alibaba-token-plan")
    );
    let bundle = build_bundle(&store, &options).unwrap();
    let ids: Vec<_> = bundle.providers.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["alibaba-token-plan", "opencode-zen"]);
    assert_eq!(bundle.providers[0].api_key, "sk-qwen-abcdefghijkl");
    let defaults = bundle.defaults.unwrap();
    assert_eq!(
        defaults.model.as_deref(),
        Some("alibaba-token-plan/qwen4-max")
    );
    assert_eq!(
        bundle.models.unwrap().allowed,
        ["alibaba-token-plan/qwen4-max", "opencode-zen/x"]
    );
}
