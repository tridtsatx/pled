//! The registry as the settings screen lists it: every entry where the layout
//! placed it, per tab or matched by a search.

use pled_harness_config::registry::{self, SettingEntry, SettingsTab};

/// One row of the screen: a registry entry where the layout placed it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub tab: SettingsTab,
    pub group: &'static str,
    pub entry: &'static SettingEntry,
}

/// Every placed row in screen order.
fn layout_rows() -> impl Iterator<Item = Row> {
    registry::LAYOUT.iter().flat_map(|group| {
        group.keys.iter().filter_map(move |key| {
            registry::find_entry(key).map(|entry| Row {
                tab: group.tab,
                group: group.name,
                entry,
            })
        })
    })
}

/// The rows of one tab.
pub fn tab_rows(tab: SettingsTab) -> Vec<Row> {
    layout_rows().filter(|row| row.tab == tab).collect()
}

/// Rows matching every whitespace-separated term of `query`, case-insensitive,
/// against the label, the dotted key, the description and the group name.
/// An empty query matches nothing.
pub fn search(query: &str) -> Vec<Row> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    layout_rows()
        .filter(|row| {
            let fields = [
                entry_label(row.entry).to_lowercase(),
                row.entry.dotted_key.to_lowercase(),
                entry_description(row.entry).to_lowercase(),
                group_name(row.group).to_lowercase(),
                row.entry.label.to_lowercase(),
                row.entry.description.to_lowercase(),
                row.group.to_lowercase(),
            ];
            terms
                .iter()
                .all(|term| fields.iter().any(|field| field.contains(term.as_str())))
        })
        .collect()
}

/// The `.ftl` id stem of a registry key: `ui.show_thinking` -> `ui-show-thinking`.
pub fn registry_slug(dotted_key: &str) -> String {
    dotted_key.replace(['.', '_'], "-")
}

fn name_slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

/// The tab's name in the current language.
pub fn tab_label(tab: SettingsTab) -> String {
    let english = tab.label();
    pled_harness_i18n::tr_or(&format!("registry-tab-{}", name_slug(english)), english)
}

/// A group's name in the current language.
pub fn group_name(group: &str) -> String {
    pled_harness_i18n::tr_or(&format!("registry-group-{}", name_slug(group)), group)
}

/// The entry's label in the current language; the registry's own text where there is no
/// translation entry.
pub fn entry_label(entry: &SettingEntry) -> String {
    pled_harness_i18n::tr_or(
        &format!("registry-{}-label", registry_slug(entry.dotted_key)),
        entry.label,
    )
}

/// An enum value as the settings screens show it: the translated label of the profile rows
/// (`registry-value-profiles-<field>-<value>`, one set for every tier), else the raw value.
pub fn value_label(entry: &SettingEntry, raw: &str) -> String {
    match profile_field(entry.dotted_key) {
        Some(field) => profile_value_label(field, raw),
        None => raw.to_owned(),
    }
}

/// The label of `value` of a profile `field` (`prompt`, `edit`, `pruning`, `default_effort`).
pub fn profile_value_label(field: &str, value: &str) -> String {
    pled_harness_i18n::tr_or(
        &format!(
            "registry-value-profiles-{}-{}",
            registry_slug(field),
            registry_slug(value)
        ),
        value,
    )
}

/// `profiles.<tier>.<field>` -> `<field>`.
fn profile_field(dotted_key: &str) -> Option<&str> {
    let rest = dotted_key.strip_prefix("profiles.")?;
    rest.split_once('.').map(|(_, field)| field)
}

/// The entry's description in the current language, summary and detail joined by `\n` as in
/// the registry.
pub fn entry_description(entry: &SettingEntry) -> String {
    pled_harness_i18n::tr_or(
        &format!("registry-{}-desc", registry_slug(entry.dotted_key)),
        entry.description,
    )
}

/// The description's first line.
pub fn entry_summary(entry: &SettingEntry) -> String {
    let text = entry_description(entry);
    text.split_once('\n')
        .map_or(text.as_str(), |(summary, _)| summary)
        .to_owned()
}

/// The description's detail paragraph, when it has one.
pub fn entry_detail(entry: &SettingEntry) -> Option<String> {
    let text = entry_description(entry);
    text.split_once('\n')
        .map(|(_, detail)| detail.trim().to_owned())
        .filter(|detail| !detail.is_empty())
}

/// When a change takes effect, in the current language.
pub fn apply_label(mode: registry::ApplyMode) -> String {
    let english = mode.as_str();
    pled_harness_i18n::tr_or(&format!("registry-apply-{}", name_slug(english)), english)
}

/// The values a setting offers beyond its registry kind, when the list is only known at
/// runtime (the languages installed). `None` for every other key.
pub fn dynamic_choices(dotted_key: &str) -> Option<Vec<crate::language::Choice>> {
    (dotted_key == "ui.language").then(crate::language::choices)
}

#[cfg(test)]
#[path = "settings_catalog_tests.rs"]
mod settings_catalog_tests;
