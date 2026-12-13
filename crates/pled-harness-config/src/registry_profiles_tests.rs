use pled_harness_types::model::ModelTier;
use pled_harness_types::{Config, EditFormat, ModelProfile, PromptVariant, PruningMode};

use super::*;
use crate::registry::{find_entry, read_value, reset_in_config, validate, validate_config};

#[test]
fn every_row_default_is_the_builtin_value() {
    let config = Config::default();
    for entry in ENTRIES {
        assert_eq!(
            read_value(&config, entry.dotted_key).as_deref(),
            Some(entry.default_value),
            "{}",
            entry.dotted_key
        );
    }
    validate_config(&config).expect("defaults are valid");
}

#[test]
fn rows_write_the_tier_override_and_reset_drops_it() {
    let mut config = Config::default();
    for (key, raw) in [
        ("profiles.flash.prompt", "minimal"),
        ("profiles.flash.edit", "whole_file_under"),
        ("profiles.flash.whole_file_lines", "120"),
        ("profiles.flash.pruning", "aggressive_rules"),
        ("profiles.flash.keep_turns", "2"),
        ("profiles.flash.compact_ceiling", "0.5"),
        ("profiles.flash.default_effort", "high"),
        ("profiles.flash.counter_line", "true"),
    ] {
        let value = validate(key, raw).expect(key);
        crate::registry::apply_to_config(&mut config, key, &value);
    }
    assert_eq!(
        config.model_profile(ModelTier::Flash),
        ModelProfile {
            prompt: PromptVariant::Minimal,
            edit: EditFormat::WholeFileUnder { lines: 120 },
            pruning: PruningMode::AggressiveRules { keep_turns: 2 },
            compact_ceiling: 0.5,
            default_effort: Effort::High,
            counter_line: true,
        }
    );
    assert_eq!(
        read_value(&config, "profiles.flash.compact_ceiling").as_deref(),
        Some("0.50")
    );
    reset_in_config(&mut config, "profiles.flash.prompt");
    assert_eq!(config.profiles.flash.prompt, None);
    assert_eq!(
        config.model_profile(ModelTier::Flash).prompt,
        PromptVariant::Compact
    );
    reset_in_config(&mut config, "profiles.flash");
    assert!(config.profiles.flash.is_empty());
}

#[test]
fn the_ceiling_stays_between_a_tenth_and_ninety_five_percent() {
    assert!(validate("profiles.nano.compact_ceiling", "0.05").is_err());
    assert!(validate("profiles.nano.compact_ceiling", "0.96").is_err());
    assert!(validate("profiles.nano.compact_ceiling", "0.95").is_ok());
    assert!(validate("profiles.nano.edit", "patch").is_err());
    assert!(validate("profiles.nano.keep_turns", "0").is_err());

    let mut config = Config::default();
    config.profiles.nano.compact_ceiling = Some(1.5);
    crate::registry::repair_config(&mut config);
    assert_eq!(config.profiles.nano.compact_ceiling, Some(0.95));
}

#[test]
fn unknown_tiers_and_fields_are_not_profile_rows() {
    assert!(find_entry("profiles.ultra.prompt").is_none());
    let mut config = Config::default();
    assert!(!apply(
        &mut config,
        "profiles.flash.colour",
        &toml::Value::Boolean(true)
    ));
    assert!(!reset(&mut config, "profiles.ultra"));
    assert_eq!(read(&config, "profiles.flash.colour"), None);
}

#[test]
fn the_global_threshold_and_effort_are_unset_by_default_and_reset_to_unset() {
    let mut config = Config::default();
    assert_eq!(
        read_value(&config, "context.compaction_threshold").as_deref(),
        Some("")
    );
    assert_eq!(read_value(&config, "provider.effort").as_deref(), Some(""));
    let value = validate("context.compaction_threshold", "0.7").unwrap();
    crate::registry::apply_to_config(&mut config, "context.compaction_threshold", &value);
    assert_eq!(config.context.compaction_threshold, Some(0.7));
    let value = validate("provider.effort", "max").unwrap();
    crate::registry::apply_to_config(&mut config, "provider.effort", &value);
    assert_eq!(config.provider.effort, Some(Effort::Max));
    reset_in_config(&mut config, "context.compaction_threshold");
    reset_in_config(&mut config, "provider.effort");
    assert_eq!(config.context.compaction_threshold, None);
    assert_eq!(config.provider.effort, None);
}
