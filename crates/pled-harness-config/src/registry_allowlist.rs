//! `provider.allowed_models` row of the settings registry.
//!
//! Stored in `config.toml` as `[provider] allowed_models = ["devin/swe-2-1"]`
//! and edited in Settings as a comma-separated list (empty = all models).

use pled_harness_types::Config;
use pled_harness_types::config::allowlist;

use super::{ApplyMode, Clients, SettingEntry, SettingKind, ValidationError};

pub(super) const KEY: &str = "provider.allowed_models";

pub(super) const ENTRY: SettingEntry = SettingEntry {
    dotted_key: KEY,
    label: "Allowed Models",
    description: "Comma-separated list of allowed provider/model or provider/* routes (empty = all models allowed)\nWhen set, every other model — including OpenCode Zen free models — is hidden from the picker and refused if selected.",
    section: "provider",
    default_value: "",
    kind: SettingKind::String,
    apply: ApplyMode::Immediate,
    clients: Clients::Both,
};

/// Current allowlist as a comma-separated string, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    (dotted_key == KEY).then(|| config.provider.allowed_models.join(", "))
}

/// Validate a comma-separated candidate string into a TOML array of strings.
pub(super) fn validate(
    dotted_key: &str,
    candidate: &str,
) -> Option<Result<toml::Value, ValidationError>> {
    if dotted_key != KEY {
        return None;
    }
    let mut validated = Vec::new();
    for item in allowlist::parse_csv(candidate) {
        match allowlist::validate_entry(&item) {
            Ok(clean) => validated.push(toml::Value::String(clean)),
            Err(_) => return Some(Err(ValidationError::InvalidModelAllowlist { value: item })),
        }
    }
    Some(Ok(toml::Value::Array(validated)))
}

/// Apply `value` (array or comma-separated string) to `config.provider.allowed_models`.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    if dotted_key != KEY {
        return false;
    }
    match value {
        toml::Value::Array(items) => {
            config.provider.allowed_models = items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
        toml::Value::String(s) => {
            config.provider.allowed_models = allowlist::parse_csv(s);
        }
        _ => {}
    }
    true
}

#[cfg(test)]
#[path = "registry_allowlist_tests.rs"]
mod registry_allowlist_tests;
