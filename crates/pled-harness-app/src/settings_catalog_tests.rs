use std::collections::HashSet;

use pled_harness_config::registry::{self, ApplyMode, SettingsTab};

use super::*;

/// Tabs whose entries are translated: every entry placed on them needs `registry-<key>-label`
/// and `-desc` in English, equal to the registry text. Grow the list as tabs are converted.
const TRANSLATED_TABS: &[SettingsTab] = &SettingsTab::ALL;

fn english(key: &str) -> Option<String> {
    pled_harness_i18n::Localizer::builtin().get(key, &[])
}

#[test]
fn every_tab_group_and_apply_mode_has_an_english_name() {
    for tab in SettingsTab::ALL {
        let key = format!("registry-tab-{}", name_slug(tab.label()));
        assert_eq!(english(&key).as_deref(), Some(tab.label()), "{key}");
    }
    for group in registry::LAYOUT {
        let key = format!("registry-group-{}", name_slug(group.name));
        assert_eq!(english(&key).as_deref(), Some(group.name), "{key}");
    }
    for mode in [
        ApplyMode::Immediate,
        ApplyMode::NextTurn,
        ApplyMode::Restart,
        ApplyMode::RestartClient,
    ] {
        let key = format!("registry-apply-{}", name_slug(mode.as_str()));
        assert_eq!(english(&key).as_deref(), Some(mode.as_str()), "{key}");
    }
}

#[test]
fn translated_tabs_repeat_the_registry_text_exactly() {
    for tab in TRANSLATED_TABS {
        for row in tab_rows(*tab) {
            let slug = registry_slug(row.entry.dotted_key);
            assert_eq!(
                english(&format!("registry-{slug}-label")).as_deref(),
                Some(row.entry.label),
                "label of {}",
                row.entry.dotted_key
            );
            assert_eq!(
                english(&format!("registry-{slug}-desc")).as_deref(),
                Some(row.entry.description),
                "description of {}",
                row.entry.dotted_key
            );
        }
    }
}

#[test]
fn registry_slugs_do_not_collide() {
    let mut seen = HashSet::new();
    for group in registry::LAYOUT {
        for key in group.keys {
            assert!(
                seen.insert(registry_slug(key)),
                "{key} collides with another key"
            );
        }
    }
}

#[test]
fn helpers_fall_back_to_the_registry_text() {
    let entry = registry::find_entry("exec.max_tasks").expect("entry");
    assert_eq!(entry_label(entry), entry.label);
    assert_eq!(entry_summary(entry), entry.summary());
}

#[test]
fn every_profile_enum_value_has_a_label_in_both_languages() {
    let ids = |code: &str| -> HashSet<String> {
        pled_harness_i18n::catalog::embedded_sources(code)
            .iter()
            .flat_map(|(_, source)| pled_harness_i18n::catalog::raw_entries(source))
            .map(|entry| entry.id)
            .collect()
    };
    let (en, ru) = (ids("en"), ids("ru"));
    let mut checked = 0;
    let keys = pled_harness_types::ModelTier::ALL.iter().flat_map(|tier| {
        ["prompt", "edit", "pruning", "default_effort"]
            .map(|field| format!("profiles.{}.{field}", tier.as_str()))
    });
    for key in keys {
        let entry = registry::find_entry(&key).expect("a profile row");
        let registry::SettingKind::Enum { options } = entry.kind else {
            panic!("{key} is an enum row");
        };
        let field = profile_field(entry.dotted_key).expect("a profile key has a field");
        for option in options {
            let key = format!(
                "registry-value-profiles-{}-{}",
                registry_slug(field),
                registry_slug(option)
            );
            assert!(en.contains(&key) && ru.contains(&key), "{key}");
            checked += 1;
        }
    }
    assert!(checked >= 4 * 17, "every tier's four enum rows: {checked}");
}

#[test]
fn profile_values_read_as_their_label_and_other_enums_stay_raw() {
    let pruning = registry::find_entry("profiles.flash.pruning").expect("row");
    assert_eq!(
        value_label(pruning, "model_marks"),
        "model marks, harness applies"
    );
    let effort = registry::find_entry("profiles.nano.default_effort").expect("row");
    assert_eq!(value_label(effort, "xhigh"), "extra high");
    // No label for it: the raw value stands.
    assert_eq!(value_label(pruning, "unheard_of"), "unheard_of");
    let color = registry::find_entry("ui.color").expect("row");
    assert_eq!(value_label(color, "auto"), "auto");
}
