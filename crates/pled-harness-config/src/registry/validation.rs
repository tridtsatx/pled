//! Validate setting edits and repair invalid or inconsistent configuration values.

use pled_harness_i18n::t;
use pled_harness_types::Config;

use super::{
    SETTINGS, SettingEntry, SettingKind, allowlist, apply_to_config, find_entry, instructions,
    parse_fusion_pair, parse_restricted_models, parse_transport_args, read_value, remote, sandbox,
    skills, tool_toggle_key,
};

#[derive(Clone, Debug, thiserror::Error, PartialEq)]
pub enum ValidationError {
    #[error("{}", t!("config-setting-unknown", key = .key))]
    UnknownKey { key: String },
    #[error("{}", t!("config-invalid-bool", value = .value))]
    InvalidBool { value: String },
    #[error("{}", t!("config-invalid-integer", value = .value))]
    InvalidInteger {
        value: String,
        source: std::num::ParseIntError,
    },
    #[error("{}", t!("config-integer-range", value = .value.to_string(), min = .min.to_string(), max = .max.to_string()))]
    IntegerOutOfRange { value: i64, min: i64, max: i64 },
    #[error("{}", t!("config-invalid-float", value = .value))]
    InvalidFloat {
        value: String,
        source: std::num::ParseFloatError,
    },
    #[error("{}", t!("config-float-range", value = .value.to_string(), min = .min.to_string(), max = .max.to_string()))]
    FloatOutOfRange { value: f64, min: f64, max: f64 },
    #[error("{}", t!("config-invalid-option", value = .value, options = .options.join(", ")))]
    InvalidOption { value: String, options: Vec<String> },
    #[error("{}", t!("config-invalid-ups", value = .value, range = format!("{UPS_RANGE:?}")))]
    InvalidUps { value: String },
    #[error("{}", t!("config-invalid-fusion", value = .value))]
    InvalidFusion { value: String },
    #[error("{}", t!("config-not-editable", key = .key, command = .command))]
    NotDirectlyEditable { key: String, command: String },
    #[error("{}", t!("config-invalid-duration", value = .value))]
    InvalidDuration { value: String },
    #[error("{}", t!("config-invalid-model", value = .value, max = pled_harness_types::config::allowlist::MAX_PATTERN_CHARS))]
    InvalidModelAllowlist { value: String },
    #[error("{}", t!("config-invalid-relay", value = .value, max = pled_harness_types::remote::REMOTE_RELAY_URL_MAX_CHARS))]
    InvalidRelayUrl { value: String },
    #[error("{}", t!("config-invalid-instruction", value = .value))]
    InvalidInstructionFile { value: String },
    #[error("{}", t!("config-invalid-sandbox-path", value = format!("{:?}", .value), max = pled_harness_types::config::sandbox_config::MAX_ENTRY_CHARS))]
    InvalidSandboxPath { value: String },
    #[error("{}", t!("registry-sandbox-network-invalid-host", pattern = format!("{:?}", .pattern)))]
    InvalidSandboxHost { pattern: String },
    #[error("{}", t!("registry-sandbox-network-invalid-wildcard", pattern = format!("{:?}", .pattern)))]
    InvalidSandboxWildcard { pattern: String },
    #[error("{}", t!("registry-sandbox-list-limit", limit = .limit.to_string()))]
    SandboxListLimit { limit: usize },
    #[error("{}", t!("config-skill-list-limit", limit = .limit.to_string()))]
    SkillListLimit { limit: usize },
    #[error("{}", t!("config-skill-name-long", value = .value, max = .max.to_string()))]
    SkillNameTooLong { value: String, max: usize },
    #[error("{}", t!("config-exceeds", value = .value.to_string(), key = .ceiling_key.to_string(), ceiling = .ceiling.to_string()))]
    Exceeds {
        value: u64,
        ceiling_key: &'static str,
        ceiling: u64,
    },
}

/// String settings that hold a duration literal (`parse_interval_secs`).
const DURATION_KEYS: &[&str] = &["context.idle.warm_for", "context.idle.ttl"];

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("{}", t!("config-invalid-setting", key = .key.to_string(), reason = .reason.to_string()))]
pub struct ConfigValidationError {
    pub key: &'static str,
    pub reason: ValidationError,
}

#[derive(Debug, PartialEq)]
pub struct ConfigRepair {
    pub key: &'static str,
    pub reason: ValidationError,
    pub chosen: toml::Value,
}

/// The numbers `ui.ups` accepts. Validation and repair both read it, so a
/// clamped frame rate is the same one an edit would have accepted.
const UPS_RANGE: std::ops::RangeInclusive<i64> = 1..=240;

/// `ui.fusion` as the config file holds it: `[ui.fusion]` with `planner` and
/// `implementer`, the shape `FusionConfig` deserializes from.
fn fusion_table(fusion: &pled_harness_types::config::FusionConfig) -> toml::Value {
    let mut table = toml::Table::new();
    table.insert(
        "planner".to_string(),
        toml::Value::String(fusion.planner.clone()),
    );
    table.insert(
        "implementer".to_string(),
        toml::Value::String(fusion.implementer.clone()),
    );
    toml::Value::Table(table)
}

fn validate_bool(candidate: &str) -> Result<toml::Value, ValidationError> {
    let trimmed = candidate.trim();
    if trimmed == "true" {
        Ok(toml::Value::Boolean(true))
    } else if trimmed == "false" {
        Ok(toml::Value::Boolean(false))
    } else {
        Err(ValidationError::InvalidBool {
            value: candidate.to_string(),
        })
    }
}

pub fn validate_candidate(
    entry: &SettingEntry,
    candidate: &str,
) -> Result<toml::Value, ValidationError> {
    let trimmed = candidate.trim();
    // Empty is "unset" where the default is empty (`provider.effort`,
    // `context.compaction_threshold`): the value comes from elsewhere.
    if trimmed.is_empty()
        && entry.default_value.is_empty()
        && matches!(
            entry.kind,
            SettingKind::Enum { .. } | SettingKind::Float { .. }
        )
    {
        return Ok(toml::Value::String(String::new()));
    }
    match entry.kind {
        SettingKind::Bool => validate_bool(candidate),
        SettingKind::Integer { min, max } => {
            if trimmed.is_empty() && entry.dotted_key == "font.size" {
                Ok(toml::Value::String(String::new()))
            } else {
                match trimmed.parse::<i64>() {
                    Ok(val) => {
                        if val < min || val > max {
                            Err(ValidationError::IntegerOutOfRange {
                                value: val,
                                min,
                                max,
                            })
                        } else {
                            Ok(toml::Value::Integer(val))
                        }
                    }
                    Err(source) => Err(ValidationError::InvalidInteger {
                        value: candidate.to_string(),
                        source,
                    }),
                }
            }
        }
        SettingKind::Float { min, max } => match trimmed.parse::<f64>() {
            Ok(val) => {
                if val.is_nan() || val < min || val > max {
                    Err(ValidationError::FloatOutOfRange {
                        value: val,
                        min,
                        max,
                    })
                } else {
                    Ok(toml::Value::Float(val))
                }
            }
            Err(source) => Err(ValidationError::InvalidFloat {
                value: candidate.to_string(),
                source,
            }),
        },
        SettingKind::Enum { options } => {
            if options.contains(&trimmed) {
                Ok(toml::Value::String(trimmed.to_string()))
            } else {
                Err(ValidationError::InvalidOption {
                    value: candidate.to_string(),
                    options: options.iter().map(|s| s.to_string()).collect(),
                })
            }
        }
        SettingKind::String => {
            if entry.dotted_key == "ui.ups" {
                if trimmed == "auto" || trimmed == "dynamic" {
                    Ok(toml::Value::String(trimmed.to_string()))
                } else if let Ok(n) = trimmed.parse::<i64>() {
                    if UPS_RANGE.contains(&n) {
                        Ok(toml::Value::Integer(n))
                    } else {
                        Err(ValidationError::InvalidUps {
                            value: candidate.to_string(),
                        })
                    }
                } else {
                    Err(ValidationError::InvalidUps {
                        value: candidate.to_string(),
                    })
                }
            } else if entry.dotted_key == "ui.fusion" {
                // Empty is "no fusion" (the registry default, applied as
                // `None`); anything else must be a whole pair, written as the
                // table `FusionConfig` loads from.
                if trimmed.is_empty() {
                    Ok(toml::Value::String(String::new()))
                } else {
                    parse_fusion_pair(trimmed)
                        .map(|fusion| fusion_table(&fusion))
                        .ok_or_else(|| ValidationError::InvalidFusion {
                            value: candidate.to_string(),
                        })
                }
            } else if let Some(result) = allowlist::validate(entry.dotted_key, trimmed) {
                result
            } else if let Some(result) = instructions::validate(entry.dotted_key, trimmed) {
                result
            } else if let Some(result) = remote::validate(entry.dotted_key, trimmed) {
                result
            } else if let Some(result) = skills::validate(entry.dotted_key, trimmed) {
                result
            } else if let Some(result) = sandbox::validate(entry.dotted_key, trimmed) {
                result
            } else if entry.dotted_key == "agents.restricted_models" {
                Ok(toml::Value::Array(
                    parse_restricted_models(trimmed)
                        .into_iter()
                        .map(toml::Value::String)
                        .collect(),
                ))
            } else if entry.dotted_key == "transports.antigravity.args" {
                Ok(toml::Value::Array(
                    parse_transport_args(trimmed)
                        .into_iter()
                        .map(toml::Value::String)
                        .collect(),
                ))
            } else if DURATION_KEYS.contains(&entry.dotted_key) {
                // An empty value is only legal where the default is empty (`ttl`).
                let empty_ok = trimmed.is_empty() && entry.default_value.is_empty();
                if empty_ok || pled_harness_types::parse_interval_secs(trimmed).is_some() {
                    Ok(toml::Value::String(trimmed.to_string()))
                } else {
                    Err(ValidationError::InvalidDuration {
                        value: candidate.to_string(),
                    })
                }
            } else {
                Ok(toml::Value::String(trimmed.to_string()))
            }
        }
        SettingKind::Action { command } => Err(ValidationError::NotDirectlyEditable {
            key: entry.dotted_key.to_string(),
            command: command.to_string(),
        }),
    }
}

pub fn validate(dotted_key: &str, candidate: &str) -> Result<toml::Value, ValidationError> {
    if tool_toggle_key(dotted_key).is_some() {
        return validate_bool(candidate);
    }
    let entry = find_entry(dotted_key).ok_or_else(|| ValidationError::UnknownKey {
        key: dotted_key.to_string(),
    })?;
    validate_candidate(entry, candidate)
}

/// `(key, ceiling_key)` pairs whose order matters: each value is legal on its
/// own, yet breaks the one it is measured against. The registry table describes
/// ranges, these describe agreements between two of them, so they live beside
/// it rather than in it. Every `ceiling_key` is never a `key` — the repair loop
/// lowers keys only, so lowering always terminates.
const CROSS_FIELD_RULES: &[(&str, &str)] = &[
    // A tool result larger than the whole window can never be sent: the turn
    // compacts forever without making progress.
    (
        "context.tool_output_cap_chars",
        "context.default_context_window",
    ),
    // An MCP sampling completion asking for more tokens than the window holds
    // fails at the provider every time it is used.
    ("mcp.sampling_max_tokens", "context.default_context_window"),
    // The in-RAM tail mirrors the spool file; a tail above the spool cap is
    // memory nothing can ever fill.
    ("exec.tail_bytes", "exec.max_spool_bytes"),
];

/// The number a cross-field key carries, read wide enough to compare a byte
/// count with a token count.
fn cross_field_value(config: &Config, key: &str) -> u64 {
    match key {
        "context.tool_output_cap_chars" => config.context.tool_output_cap_chars as u64,
        "context.default_context_window" => config.context.default_context_window as u64,
        "mcp.sampling_max_tokens" => config.mcp.sampling_max_tokens as u64,
        "exec.tail_bytes" => config.exec.tail_bytes as u64,
        "exec.max_spool_bytes" => config.exec.max_spool_bytes,
        _ => 0,
    }
}

pub fn cross_field_violation(config: &Config) -> Option<ConfigValidationError> {
    CROSS_FIELD_RULES.iter().find_map(|(key, ceiling_key)| {
        let value = cross_field_value(config, key);
        let ceiling = cross_field_value(config, ceiling_key);
        (value > ceiling).then_some(ConfigValidationError {
            key,
            reason: ValidationError::Exceeds {
                value,
                ceiling_key,
                ceiling,
            },
        })
    })
}

pub fn validate_config(config: &Config) -> Result<(), ConfigValidationError> {
    for entry in SETTINGS {
        if entry.dotted_key == sandbox::NETWORK_ALLOW {
            sandbox::checked_hosts(config)?;
            continue;
        }
        if matches!(entry.kind, SettingKind::Action { .. }) {
            continue;
        }
        let value = read_value(config, entry.dotted_key).ok_or_else(|| ConfigValidationError {
            key: entry.dotted_key,
            reason: ValidationError::UnknownKey {
                key: entry.dotted_key.to_string(),
            },
        })?;
        validate_candidate(entry, &value).map_err(|error| ConfigValidationError {
            key: entry.dotted_key,
            reason: error,
        })?;
    }

    cross_field_violation(config).map_or(Ok(()), Err)
}

/// The nearest in-range value for a setting [`validate_candidate`] rejected: a
/// number is pulled to the bound it crossed, a value that is not a number at
/// all (an `ups` written as a word) falls back to the registry default.
/// `None` for `Action` rows, which hold no value.
fn repaired_value(entry: &'static SettingEntry, current: &str) -> Option<toml::Value> {
    let trimmed = current.trim();
    match entry.kind {
        SettingKind::Integer { min, max } => Some(match trimmed.parse::<i64>() {
            Ok(value) => toml::Value::Integer(value.clamp(min, max)),
            Err(_) => toml::Value::Integer(entry.default_value.parse::<i64>().unwrap_or(min)),
        }),
        SettingKind::Float { min, max } => Some(match trimmed.parse::<f64>() {
            Ok(value) if !value.is_nan() => toml::Value::Float(value.clamp(min, max)),
            _ => toml::Value::Float(entry.default_value.parse::<f64>().unwrap_or(min)),
        }),
        SettingKind::Enum { options } => Some(toml::Value::String(
            options
                .iter()
                .find(|option| **option == trimmed)
                .copied()
                .unwrap_or(entry.default_value)
                .to_string(),
        )),
        SettingKind::String => {
            if entry.dotted_key == "ui.ups" {
                return Some(match trimmed.parse::<i64>() {
                    Ok(value) => {
                        toml::Value::Integer(value.clamp(*UPS_RANGE.start(), *UPS_RANGE.end()))
                    }
                    Err(_) => validate_candidate(entry, entry.default_value).ok()?,
                });
            }
            validate_candidate(entry, entry.default_value).ok()
        }
        SettingKind::Bool | SettingKind::Action { .. } => None,
    }
}

/// Bring every out-of-range or disagreeing value in `config` back into what the
/// runtime accepts and report what moved. Loading calls this instead of
/// refusing the file: a stale out-of-range number is a wrong value, not a
/// reason to leave the user without a working Pled Harness. Nothing is written back
/// to disk — the file keeps the number the user typed until they next edit it
/// through `/config`.
pub fn repair_config(config: &mut Config) -> Vec<ConfigRepair> {
    let mut repairs = Vec::new();
    for entry in SETTINGS {
        if entry.dotted_key == sandbox::NETWORK_ALLOW {
            match sandbox::checked_hosts(config) {
                Ok(hosts) => config.sandbox.network_allow = hosts,
                Err(error) => {
                    config.sandbox.network_allow.clear();
                    repairs.push(ConfigRepair {
                        key: error.key,
                        reason: error.reason,
                        chosen: toml::Value::Array(Vec::new()),
                    });
                }
            }
            continue;
        }
        if matches!(entry.kind, SettingKind::Action { .. }) {
            continue;
        }
        let Some(current) = read_value(config, entry.dotted_key) else {
            continue;
        };
        let Err(error) = validate_candidate(entry, &current) else {
            continue;
        };
        let Some(value) = repaired_value(entry, &current) else {
            continue;
        };
        apply_to_config(config, entry.dotted_key, &value);
        repairs.push(ConfigRepair {
            key: entry.dotted_key,
            reason: error,
            chosen: value,
        });
    }

    while let Some(violation) = cross_field_violation(config) {
        let ValidationError::Exceeds { ceiling, .. } = violation.reason else {
            break;
        };
        let chosen = toml::Value::Integer(i64::try_from(ceiling).unwrap_or(i64::MAX));
        apply_to_config(config, violation.key, &chosen);
        repairs.push(ConfigRepair {
            key: violation.key,
            reason: violation.reason,
            chosen,
        });
    }

    repairs
}
