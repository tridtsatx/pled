use pled_harness_config::registry;
use pled_harness_types::{Config, ModelInfo, ModelRoute, ModelTier, PromptVariant};

use super::settings_profiles::{
    ProfileSectionItem, profile_keys, profile_select_options, profile_table_key, route_tier,
    row_applies,
};

fn value_of(profile: &ProfileSectionItem, label: &str) -> String {
    profile
        .rows
        .iter()
        .find(|r| r.label == label)
        .map(|r| r.value.to_string())
        .unwrap_or_default()
}

#[test]
fn there_is_one_profile_per_tier_strongest_first() {
    let profiles = ProfileSectionItem::for_config(&Config::default());
    let tiers: Vec<_> = profiles.iter().map(|p| p.tier).collect();
    assert_eq!(tiers, ModelTier::ALL);
    let names: Vec<_> = profiles.iter().map(|p| p.name.to_string()).collect();
    assert_eq!(names, ["Frontier", "Standard", "Flash", "Nano"]);
    assert!(profiles.iter().all(|p| !p.customized));
}

#[test]
fn profiles_follow_the_tier_not_name_globs() {
    for profile in ProfileSectionItem::for_config(&Config::default()) {
        assert_eq!(
            profile.match_pattern.to_string(),
            format!("models in the {} tier", profile.tier.as_str())
        );
        assert!(!profile.match_pattern.contains('*'));
        assert_eq!(profile.rows.len(), 6, "{}", profile.name);
    }
}

#[test]
fn compaction_threshold_falls_with_the_tier() {
    let config = Config::default();
    let at = |tier| {
        let value = value_of(
            &ProfileSectionItem::from_config(&config, tier),
            "Compact at",
        );
        value
            .split('%')
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(0)
    };
    assert_eq!(at(ModelTier::Frontier), 85);
    assert!(at(ModelTier::Frontier) > at(ModelTier::Standard));
    assert!(at(ModelTier::Standard) > at(ModelTier::Flash));
    assert!(at(ModelTier::Flash) > at(ModelTier::Nano));
}

#[test]
fn cards_show_the_effective_profile() {
    let mut config = Config::default();
    config.profiles.flash.prompt = Some(PromptVariant::Minimal);
    config.profiles.flash.whole_file_lines = Some(90);
    let flash = ProfileSectionItem::from_config(&config, ModelTier::Flash);
    assert!(flash.customized);
    assert_eq!(value_of(&flash, "System prompt"), "minimal");
    assert_eq!(value_of(&flash, "Edit format"), "whole file for < 90 lines");
    assert!(!ProfileSectionItem::from_config(&config, ModelTier::Nano).customized);

    config.context.compaction_threshold = Some(0.5);
    let nano = ProfileSectionItem::from_config(&config, ModelTier::Nano);
    assert_eq!(value_of(&nano, "Compact at"), "50% of window");
    let note = nano
        .rows
        .iter()
        .find(|r| r.label == "Compact at")
        .and_then(|r| r.note.clone());
    assert!(note.is_some_and(|n| n.contains("context.compaction_threshold")));
}

#[test]
fn editor_keys_are_registry_rows_and_the_table_key_resets_them() {
    for tier in ModelTier::ALL {
        for key in profile_keys(tier) {
            assert!(registry::find_entry(key).is_some(), "{key}");
            assert!(key.starts_with(&format!("{}.", profile_table_key(tier))));
        }
    }
    let mut config = Config::default();
    config.profiles.nano.counter_line = Some(true);
    registry::reset_in_config(&mut config, profile_table_key(ModelTier::Nano));
    assert!(config.profiles.nano.is_empty());
}

#[test]
fn parameter_rows_show_only_with_the_kind_that_reads_them() {
    let config = Config::default();
    assert!(row_applies(
        &config,
        ModelTier::Flash,
        "profiles.flash.whole_file_lines"
    ));
    assert!(!row_applies(
        &config,
        ModelTier::Frontier,
        "profiles.frontier.whole_file_lines"
    ));
    assert!(row_applies(
        &config,
        ModelTier::Nano,
        "profiles.nano.keep_turns"
    ));
    assert!(!row_applies(
        &config,
        ModelTier::Flash,
        "profiles.flash.keep_turns"
    ));
    assert!(row_applies(
        &config,
        ModelTier::Flash,
        "profiles.flash.prompt"
    ));
}

#[test]
fn every_enum_value_has_a_label() {
    let options = profile_select_options();
    assert_eq!(options.len(), 4 * 4);
    for (key, items) in options {
        let Some(registry::SettingKind::Enum { options: raw }) =
            registry::find_entry(key).map(|e| e.kind)
        else {
            panic!("{key} is not an enum row");
        };
        let values: Vec<&str> = items.iter().map(|i| i.value.as_ref()).collect();
        assert_eq!(values, raw, "{key}");
        assert!(items.iter().all(|i| !i.label.is_empty()), "{key}");
    }
}

#[test]
fn an_unrated_model_counts_as_standard() {
    let route = ModelRoute::new("p", "m");
    let mut info = ModelInfo {
        route: route.clone(),
        ..ModelInfo::default()
    };
    assert_eq!(route_tier(&[info.clone()], &route), ModelTier::Standard);
    info.tier = Some(ModelTier::Nano);
    assert_eq!(route_tier(&[info], &route), ModelTier::Nano);
    assert_eq!(route_tier(&[], &route), ModelTier::Standard);
}
