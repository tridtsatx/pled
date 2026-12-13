//! `skills.pinned` and `skills.disabled` rows of the settings registry.
//!
//! Stored in `config.toml` as arrays of skill names and edited in Settings as
//! comma-separated lists. A project adds its own pins and disables in
//! `.pled/skills.toml`; these two are the user's global ones, and a project
//! cannot undo `disabled`.

use pled_harness_types::Config;
use pled_harness_types::config::allowlist::parse_csv;

use super::{ApplyMode, Clients, SettingEntry, SettingKind, ValidationError};

pub(super) const PINNED_KEY: &str = "skills.pinned";
pub(super) const DISABLED_KEY: &str = "skills.disabled";

/// Names per list and characters per name, as in a project's skills file.
const MAX_NAMES: usize = 64;
const MAX_NAME_CHARS: usize = 100;

pub(super) const PINNED: SettingEntry = SettingEntry {
    dotted_key: PINNED_KEY,
    label: "Pinned Skills",
    description: "Comma-separated skill names always listed in the system prompt (within the listing budget); every other skill is found with skill_search\nA project can pin more in .pled/skills.toml.",
    section: "skills",
    default_value: "",
    kind: SettingKind::String,
    apply: ApplyMode::Restart,
    clients: Clients::Both,
};

pub(super) const DISABLED: SettingEntry = SettingEntry {
    dotted_key: DISABLED_KEY,
    label: "Disabled Skills",
    description: "Comma-separated skill names that are never listed, searched or loaded, in any project\nA project's .pled/skills.toml cannot bring them back.",
    section: "skills",
    default_value: "",
    kind: SettingKind::String,
    apply: ApplyMode::Restart,
    clients: Clients::Both,
};

fn field<'a>(config: &'a mut Config, key: &str) -> Option<&'a mut Vec<String>> {
    match key {
        PINNED_KEY => Some(&mut config.skills.pinned),
        DISABLED_KEY => Some(&mut config.skills.disabled),
        _ => None,
    }
}

/// Current list as a comma-separated string, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    match dotted_key {
        PINNED_KEY => Some(config.skills.pinned.join(", ")),
        DISABLED_KEY => Some(config.skills.disabled.join(", ")),
        _ => None,
    }
}

/// Validate a comma-separated candidate into a TOML array of names.
pub(super) fn validate(
    dotted_key: &str,
    candidate: &str,
) -> Option<Result<toml::Value, ValidationError>> {
    if dotted_key != PINNED_KEY && dotted_key != DISABLED_KEY {
        return None;
    }
    let names = parse_csv(candidate);
    if names.len() > MAX_NAMES {
        return Some(Err(ValidationError::SkillListLimit { limit: MAX_NAMES }));
    }
    if let Some(long) = names.iter().find(|n| n.chars().count() > MAX_NAME_CHARS) {
        return Some(Err(ValidationError::SkillNameTooLong {
            value: long.clone(),
            max: MAX_NAME_CHARS,
        }));
    }
    Some(Ok(toml::Value::Array(
        names.into_iter().map(toml::Value::String).collect(),
    )))
}

/// Apply `value` (array or comma-separated string) to the matching list.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    let Some(list) = field(config, dotted_key) else {
        return false;
    };
    match value {
        toml::Value::Array(items) => {
            *list = items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
        toml::Value::String(s) => *list = parse_csv(s),
        _ => {}
    }
    true
}

#[cfg(test)]
#[path = "registry_skills_tests.rs"]
mod registry_skills_tests;
