//! The words the settings screen shows for a registry entry: its value, its
//! default, and the three description lines.

use pled_harness_app::settings_catalog;
use pled_harness_config::registry::{self, ApplyMode, Origin, SettingEntry, SettingKind};
use pled_harness_i18n::t;
use pled_harness_types::Config;

/// A raw registry value as the screen shows it: `on`/`off` for a bool.
fn display(entry: &SettingEntry, raw: &str) -> String {
    if matches!(entry.kind, SettingKind::Bool) {
        if raw == "true" {
            t!("common-on")
        } else {
            t!("common-off")
        }
    } else if raw.is_empty() {
        t!("tui-settings-unset")
    } else if matches!(entry.kind, SettingKind::Enum { .. }) {
        settings_catalog::value_label(entry, raw)
    } else {
        raw.to_string()
    }
}

/// The live value.
pub fn value(entry: &SettingEntry, config: &Config) -> String {
    display(
        entry,
        &registry::read_value(config, entry.dotted_key).unwrap_or_default(),
    )
}

/// The registry default.
pub fn default(entry: &SettingEntry) -> String {
    display(entry, entry.default_value)
}

/// Whether the live value differs from the default. `Action` rows hold a
/// command, not a value — their read-back ("3 servers (/mcp)") never equals
/// the default, so they never count as changed.
pub fn changed(entry: &SettingEntry, config: &Config) -> bool {
    !matches!(entry.kind, SettingKind::Action { .. }) && registry::is_modified(config, entry)
}

/// Line 2 of the description block: the entry's detail paragraph, or what it
/// accepts when it has none.
pub fn detail(entry: &SettingEntry) -> String {
    if let Some(detail) = settings_catalog::entry_detail(entry) {
        return detail;
    }
    match entry.kind {
        SettingKind::Bool => t!("tui-settings-kind-bool"),
        SettingKind::Integer { min, max } => {
            t!("tui-settings-kind-integer", min = min, max = max)
        }
        SettingKind::Float { min, max } => {
            t!("tui-settings-kind-float", min = min, max = max)
        }
        SettingKind::String => t!("tui-settings-kind-string"),
        SettingKind::Enum { options } => {
            let unset = t!("tui-settings-unset");
            let options: Vec<String> = options
                .iter()
                .map(|o| {
                    if o.is_empty() {
                        unset.clone()
                    } else {
                        settings_catalog::value_label(entry, o)
                    }
                })
                .collect();
            t!("tui-settings-kind-enum", options = options.join(", "))
        }
        SettingKind::Action { command } => {
            t!("tui-settings-kind-action", command = command)
        }
    }
}

/// Line 3: `default: X · config key: K`, then when the change applies if it
/// is not right away, and an environment override if one is live. `sep` is
/// the glyph table's ` · `.
pub fn footer(entry: &SettingEntry, config: &Config, sep: &str) -> String {
    let mut parts = Vec::with_capacity(4);
    if !matches!(entry.kind, SettingKind::Action { .. }) {
        parts.push(t!("tui-settings-footer-default", value = default(entry)));
    }
    parts.push(t!("tui-settings-footer-key", key = entry.dotted_key));
    match entry.apply {
        ApplyMode::Immediate => {}
        ApplyMode::NextTurn => parts.push(t!("tui-settings-apply-next-turn")),
        ApplyMode::Restart => parts.push(t!("tui-settings-apply-restart")),
        ApplyMode::RestartClient => parts.push(t!("tui-settings-apply-restart-client")),
    }
    match registry::value_origin(config, entry) {
        Origin::Env => parts.push(t!("tui-settings-origin-env")),
        Origin::Default | Origin::Global | Origin::Project => {}
    }
    parts.join(sep)
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod text_tests;
