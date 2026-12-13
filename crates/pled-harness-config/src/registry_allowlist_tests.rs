use pled_harness_types::Config;

use super::{ENTRY, KEY};
use crate::registry::{
    SettingsTab, ValidationError, apply_to_config, find_entry, placement, read_value,
    reset_in_config, validate, validate_config,
};

#[test]
fn allowed_models_is_registered_and_placed_on_the_model_tab() {
    assert_eq!(find_entry(KEY), Some(&ENTRY));
    let group = placement(KEY).expect("placed");
    assert_eq!(group.tab, SettingsTab::Model);
    let cfg = Config::default();
    assert_eq!(read_value(&cfg, KEY).as_deref(), Some(""));
    assert!(validate_config(&cfg).is_ok());
}

#[test]
fn allowed_models_round_trips_through_validate_apply_and_reset() {
    let mut cfg = Config::default();
    let parsed = validate(KEY, "devin/swe-2-1, openrouter/*").unwrap();
    assert_eq!(
        parsed,
        toml::Value::Array(vec![
            toml::Value::String("devin/swe-2-1".into()),
            toml::Value::String("openrouter/*".into()),
        ])
    );
    apply_to_config(&mut cfg, KEY, &parsed);
    assert_eq!(
        cfg.provider.allowed_models,
        vec!["devin/swe-2-1", "openrouter/*"]
    );
    assert_eq!(
        read_value(&cfg, KEY).as_deref(),
        Some("devin/swe-2-1, openrouter/*")
    );
    assert!(validate_config(&cfg).is_ok());

    reset_in_config(&mut cfg, KEY);
    assert!(cfg.provider.allowed_models.is_empty());
    assert_eq!(read_value(&cfg, KEY).as_deref(), Some(""));
}

#[test]
fn allowed_models_accepts_empty_and_rejects_malformed_entries() {
    let empty = validate(KEY, "   ").unwrap();
    assert_eq!(empty, toml::Value::Array(Vec::new()));

    for bad in ["swe-2-1", "devin/", "*/*", "devin/swe-*"] {
        let err = validate(KEY, bad).unwrap_err();
        assert!(
            matches!(err, ValidationError::InvalidModelAllowlist { .. }),
            "{bad}: {err}"
        );
    }
}
