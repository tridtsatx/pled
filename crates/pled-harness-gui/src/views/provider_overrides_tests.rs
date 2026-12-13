use pled_harness_config::{Paths, load};
use pled_harness_i18n::{Localizer, UserFiles};
use pled_harness_types::{Config, ModelTier};

use super::provider_auth_logic::{validate_custom_provider_edit, validate_custom_provider_form};
use super::provider_overrides_logic::{
    ProviderOverridesDraft, save_custom_provider_config, save_provider_overrides,
};

fn fixture() -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    std::fs::create_dir_all(paths.config_file.parent().unwrap()).unwrap();
    std::fs::write(&paths.config_file, "[privacy]\nzdr_only = true\n").unwrap();
    let providers = paths.config_file.with_file_name("providers.toml");
    std::fs::write(
        providers,
        r#"
[providers.gateway]
kind = "openai"
base_url = "https://example.test/v1"
catalog = false
proxy = "none"
headers = { x-route = "keep" }
extra_body = { stream_options = { include_usage = true } }
[[providers.gateway.models]]
id = "vendor/model.v1"
context_window = 32100
vision = false
[[providers.gateway.models]]
id = "sibling"
tier = "nano"
zdr = false
[providers.other]
kind = "openai"
base_url = "https://other.test/v1"
zdr = false
"#,
    )
    .unwrap();
    (dir, paths)
}

#[test]
fn overrides_save_edit_and_reset_survive_reload_without_losing_siblings() {
    let (_dir, paths) = fixture();
    let mut draft =
        ProviderOverridesDraft::from_config("gateway", "vendor/model.v1", &load(&paths).unwrap());
    draft.zdr = Some(true);
    draft.tier = Some(ModelTier::Frontier);
    draft.model_zdr = Some(false);
    let saved = save_provider_overrides(&paths, &draft).unwrap();
    assert_eq!(saved.providers["gateway"].zdr, Some(true));
    assert_eq!(
        saved.providers["gateway"].models[0].tier,
        Some(ModelTier::Frontier)
    );
    assert_eq!(saved.providers["gateway"].models[0].zdr, Some(false));

    let mut edited =
        ProviderOverridesDraft::from_config("gateway", "vendor/model.v1", &load(&paths).unwrap());
    edited.tier = Some(ModelTier::Flash);
    edited.model_zdr = Some(true);
    save_provider_overrides(&paths, &edited).unwrap();
    let reloaded = load(&paths).unwrap();
    assert_eq!(
        reloaded.providers["gateway"].models[0].tier,
        Some(ModelTier::Flash)
    );
    assert_eq!(reloaded.providers["gateway"].models[0].zdr, Some(true));

    edited.zdr = None;
    edited.tier = None;
    edited.model_zdr = None;
    save_provider_overrides(&paths, &edited).unwrap();
    let reset = load(&paths).unwrap();
    let cfg = &reset.providers["gateway"];
    assert_eq!(cfg.zdr, None);
    assert_eq!(cfg.models[0].tier, None);
    assert_eq!(cfg.models[0].zdr, None);
    assert_eq!(cfg.models[0].context_window, Some(32100));
    assert_eq!(cfg.models[0].vision, Some(false));
    assert_eq!(cfg.models[1].id, "sibling");
    assert_eq!(cfg.models[1].tier, Some(ModelTier::Nano));
    assert_eq!(cfg.models[1].zdr, Some(false));
    assert_eq!(cfg.headers["x-route"], "keep");
    assert_eq!(cfg.proxy.as_deref(), Some("none"));
    assert_eq!(
        cfg.extra_body.as_ref().unwrap()["stream_options"]["include_usage"],
        true
    );
    assert!(!cfg.catalog);
    assert_eq!(reset.providers["other"].zdr, Some(false));
    assert!(reset.privacy.zdr_only);
}

#[test]
fn builtin_overrides_need_no_api_key_and_reset_without_an_empty_overlay() {
    let (_dir, paths) = fixture();
    let mut draft =
        ProviderOverridesDraft::from_config("anthropic", "claude-test", &Config::default());
    draft.zdr = Some(false);
    draft.tier = Some(ModelTier::Standard);
    draft.model_zdr = Some(true);
    save_provider_overrides(&paths, &draft).unwrap();
    let loaded = load(&paths).unwrap();
    assert_eq!(loaded.providers["anthropic"].models[0].id, "claude-test");
    assert_eq!(
        loaded.providers["anthropic"].models[0].tier,
        Some(ModelTier::Standard)
    );
    draft.zdr = None;
    draft.tier = None;
    draft.model_zdr = None;
    save_provider_overrides(&paths, &draft).unwrap();
    assert!(!load(&paths).unwrap().providers.contains_key("anthropic"));
}

#[test]
fn custom_edits_keep_overrides_and_allow_an_unchanged_api_key() {
    let (_dir, paths) = fixture();
    let mut pins =
        ProviderOverridesDraft::from_config("gateway", "vendor/model.v1", &load(&paths).unwrap());
    pins.zdr = Some(true);
    pins.tier = Some(ModelTier::Frontier);
    pins.model_zdr = Some(false);
    save_provider_overrides(&paths, &pins).unwrap();
    let draft = validate_custom_provider_edit(
        Some("gateway"),
        "gateway",
        "https://edited.test/v1",
        "",
        "new-model",
    )
    .unwrap();
    assert!(draft.api_key.is_none());
    save_custom_provider_config(&paths, &draft, false).unwrap();
    let config = load(&paths).unwrap();
    let cfg = &config.providers["gateway"];
    assert_eq!(cfg.base_url, "https://edited.test/v1");
    assert_eq!(cfg.default_model.as_deref(), Some("new-model"));
    assert_eq!(cfg.zdr, Some(true));
    assert_eq!(cfg.models[0].tier, Some(ModelTier::Frontier));
    assert_eq!(cfg.models[0].zdr, Some(false));
    assert_eq!(cfg.models[1].tier, Some(ModelTier::Nano));
    assert_eq!(cfg.headers["x-route"], "keep");
    assert!(!cfg.catalog);
    assert!(
        validate_custom_provider_edit(Some("gateway"), "renamed", "https://edited.test", "", "")
            .is_err()
    );
    assert!(validate_custom_provider_form("new", "https://example.test", "", "").is_err());
}

#[test]
fn adding_an_existing_id_does_not_change_its_endpoint_or_remove_its_pins() {
    let (_dir, paths) = fixture();
    let draft =
        validate_custom_provider_form("gateway", "https://replacement.test", "key", "").unwrap();
    assert!(save_custom_provider_config(&paths, &draft, true).is_err());
    let config = load(&paths).unwrap();
    assert_eq!(
        config.providers["gateway"].base_url,
        "https://example.test/v1"
    );
    assert_eq!(
        config.providers["gateway"].models[1].tier,
        Some(ModelTier::Nano)
    );
}

#[test]
fn failed_new_key_rolls_back_only_an_unchanged_new_endpoint() {
    let (_dir, paths) = fixture();
    let draft =
        validate_custom_provider_form("fresh", "https://fresh.test", "key", "model").unwrap();
    save_custom_provider_config(&paths, &draft, true).unwrap();
    pled_harness_config::rollback_custom_provider(
        &paths,
        &draft.id,
        &draft.base_url,
        draft.default_model.as_deref(),
    )
    .unwrap();
    assert!(!load(&paths).unwrap().providers.contains_key("fresh"));
    assert_eq!(
        load(&paths).unwrap().providers["gateway"].models[1].tier,
        Some(ModelTier::Nano)
    );

    save_custom_provider_config(&paths, &draft, true).unwrap();
    let mut concurrent =
        ProviderOverridesDraft::from_config("fresh", "model", &load(&paths).unwrap());
    concurrent.zdr = Some(true);
    save_provider_overrides(&paths, &concurrent).unwrap();
    pled_harness_config::rollback_custom_provider(
        &paths,
        &draft.id,
        &draft.base_url,
        draft.default_model.as_deref(),
    )
    .unwrap();
    assert_eq!(load(&paths).unwrap().providers["fresh"].zdr, Some(true));
}

#[test]
fn all_form_validation_errors_have_distinct_english_and_russian_messages() {
    let cases = [
        ("", "https://a.test", "key"),
        ("bad.id", "https://a.test", "key"),
        ("opencode", "https://a.test", "key"),
        ("gw", "", "key"),
        ("gw", "ftp://a.test", "key"),
        ("gw", "https://", "key"),
        ("gw", "https://a.test", ""),
        ("gw", "https://a.test", "one\ntwo"),
    ];
    let en = Localizer::load("en", &UserFiles::default()).0;
    let ru = Localizer::load("ru", &UserFiles::default()).0;
    for (id, url, key) in cases {
        let error = validate_custom_provider_form(id, url, key, "").unwrap_err();
        let args = [(
            "max",
            pled_harness_i18n::Arg::from(pled_harness_types::protocol::PROVIDER_MAX_CHARS),
        )];
        let english = en.get(error.key(), &args).unwrap();
        let russian = ru.get(error.key(), &args).unwrap();
        assert_ne!(english, russian, "{error:?}");
        assert!(!english.starts_with("settings-provider-error-"));
        assert!(!russian.starts_with("settings-provider-error-"));
        assert!(!english.contains("one\ntwo"));
        assert!(!russian.contains("one\ntwo"));
    }
    let long_id = "x".repeat(pled_harness_types::protocol::PROVIDER_MAX_CHARS + 1);
    let long = validate_custom_provider_form(&long_id, "https://a.test", "key", "").unwrap_err();
    let renamed =
        validate_custom_provider_edit(Some("gw"), "other", "https://a.test", "", "").unwrap_err();
    for error in [long, renamed] {
        let args = [(
            "max",
            pled_harness_i18n::Arg::from(pled_harness_types::protocol::PROVIDER_MAX_CHARS),
        )];
        assert_ne!(
            en.get(error.key(), &args).unwrap(),
            ru.get(error.key(), &args).unwrap()
        );
    }
}
