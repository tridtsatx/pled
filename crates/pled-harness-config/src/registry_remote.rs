//! `[remote]` rows of the settings registry: whether the daemon keeps a link to the
//! relay, and which relay. Pairing and the device list are not rows — the GUI's
//! Remote page and `/remote` drive those through the daemon.

use pled_harness_types::{Config, validate_local_listen, validate_relay_url};

use super::{ApplyMode, SettingEntry, SettingKind, ValidationError};

/// Every remote row, in registry order.
pub(super) const ENTRIES: [SettingEntry; 3] = [
    SettingEntry {
        dotted_key: "remote.enabled",
        label: "Remote Control",
        description: "Keep one outbound connection to the relay so paired devices can reach this Pled Harness\nEverything between this machine and a device is end-to-end encrypted: the relay forwards bytes it cannot read. Off means no connection at all.",
        section: "remote",
        default_value: "false",
        kind: SettingKind::Bool,
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "remote.relay_url",
        label: "Relay URL",
        description: "The relay the daemon dials: wss://host[/path]\nPaired devices find this machine through the relay's room, so changing it needs a new pairing code (existing devices keep the old address).",
        section: "remote",
        default_value: pled_harness_types::DEFAULT_REMOTE_RELAY_URL,
        kind: SettingKind::String,
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "remote.local_listen",
        label: "Local Listen Address",
        description: "Optional loopback TCP address (e.g. 127.0.0.1:0 or [::1]:47321) for local pairing and control\nEmpty disables the local listener.",
        section: "remote",
        default_value: "",
        kind: SettingKind::String,
        apply: ApplyMode::Restart,
    },
];

/// The current value of a remote row, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    match dotted_key {
        "remote.enabled" => Some(config.remote.enabled.to_string()),
        "remote.relay_url" => Some(config.remote.relay_url.clone()),
        "remote.local_listen" => Some(config.remote.local_listen.clone().unwrap_or_default()),
        _ => None,
    }
}

/// Validate remote string settings; `None` for any other key.
pub(super) fn validate(
    dotted_key: &str,
    candidate: &str,
) -> Option<Result<toml::Value, ValidationError>> {
    match dotted_key {
        "remote.relay_url" => {
            let trimmed = candidate.trim();
            Some(match validate_relay_url(trimmed) {
                Ok(()) => Ok(toml::Value::String(trimmed.to_string())),
                Err(_) => Err(ValidationError::InvalidRelayUrl {
                    value: candidate.to_string(),
                }),
            })
        }
        "remote.local_listen" => {
            let trimmed = candidate.trim();
            if trimmed.is_empty() {
                return Some(Ok(toml::Value::String(String::new())));
            }
            Some(match validate_local_listen(trimmed) {
                Ok(_) => Ok(toml::Value::String(trimmed.to_string())),
                Err(reason) => Err(ValidationError::InvalidLocalListen {
                    value: candidate.to_string(),
                    reason,
                }),
            })
        }
        _ => None,
    }
}

/// Apply `value` when `dotted_key` is a remote row; `false` for any other key.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    match (dotted_key, value) {
        ("remote.enabled", toml::Value::Boolean(enabled)) => config.remote.enabled = *enabled,
        ("remote.relay_url", toml::Value::String(url)) => {
            if validate_relay_url(url).is_ok() {
                config.remote.relay_url = url.trim().to_string();
            }
        }
        ("remote.local_listen", toml::Value::String(addr)) => {
            let trimmed = addr.trim();
            if trimmed.is_empty() {
                config.remote.local_listen = None;
            } else if validate_local_listen(trimmed).is_ok() {
                config.remote.local_listen = Some(trimmed.to_string());
            }
        }
        (key, _) => return ENTRIES.iter().any(|e| e.dotted_key == key),
    }
    true
}

#[cfg(test)]
#[path = "registry_remote_tests.rs"]
mod registry_remote_tests;
