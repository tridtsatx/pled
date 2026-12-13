use pled_harness_types::Config;

use super::{DISABLED_KEY, MAX_NAMES, PINNED_KEY};
use crate::registry::{
    SettingsTab, ValidationError, apply_to_config, find_entry, placement, read_value,
    reset_in_config, validate, validate_config,
};

#[test]
fn pinning_is_a_setting_on_the_plugins_tab() {
    for key in [PINNED_KEY, DISABLED_KEY] {
        assert!(find_entry(key).is_some(), "{key}");
        assert_eq!(placement(key).expect("placed").tab, SettingsTab::Plugins);
        assert_eq!(read_value(&Config::default(), key).as_deref(), Some(""));
    }
}

#[test]
fn skill_lists_round_trip_through_validate_apply_and_reset() {
    let mut cfg = Config::default();
    let parsed = validate(PINNED_KEY, "deploy, review ,, ").unwrap();
    assert_eq!(
        parsed,
        toml::Value::Array(vec![
            toml::Value::String("deploy".into()),
            toml::Value::String("review".into()),
        ])
    );
    apply_to_config(&mut cfg, PINNED_KEY, &parsed);
    apply_to_config(
        &mut cfg,
        DISABLED_KEY,
        &toml::Value::String("old, older".into()),
    );
    assert_eq!(cfg.skills.pinned, ["deploy", "review"]);
    assert_eq!(cfg.skills.disabled, ["old", "older"]);
    assert_eq!(
        read_value(&cfg, PINNED_KEY).as_deref(),
        Some("deploy, review")
    );
    assert!(validate_config(&cfg).is_ok());

    reset_in_config(&mut cfg, PINNED_KEY);
    assert!(cfg.skills.pinned.is_empty());
    assert_eq!(cfg.skills.disabled.len(), 2);
}

#[test]
fn skill_loading_and_listing_limits_round_trip_and_repair() {
    let mut config = Config::default();
    for (key, value, minimum) in [
        ("skills.inline_bytes", 8192, 256),
        ("skills.listing_budget_tokens", 1200, 100),
        ("skills.auto_pinned", 8, 0),
    ] {
        let parsed = validate(key, &value.to_string()).unwrap();
        apply_to_config(&mut config, key, &parsed);
        assert_eq!(read_value(&config, key), Some(value.to_string()));
        assert!(validate(key, &(minimum - 1).to_string()).is_err());
    }
    config.skills.inline_bytes = 1;
    config.skills.listing_budget_tokens = 1;
    config.skills.auto_pinned = 100;
    let repairs = crate::registry::repair_config(&mut config);
    assert_eq!(repairs.len(), 3);
    assert_eq!(config.skills.inline_bytes, 256);
    assert_eq!(config.skills.listing_budget_tokens, 100);
    assert_eq!(config.skills.auto_pinned, 50);
    assert!(validate_config(&config).is_ok());
}

#[test]
fn skill_lists_are_bounded() {
    let many = (0..=MAX_NAMES)
        .map(|i| format!("s{i}"))
        .collect::<Vec<_>>()
        .join(",");
    for text in [many, "x".repeat(101)] {
        let err = validate(DISABLED_KEY, &text).unwrap_err();
        assert!(
            matches!(
                err,
                ValidationError::SkillListLimit { .. } | ValidationError::SkillNameTooLong { .. }
            ),
            "{err}"
        );
    }
}
