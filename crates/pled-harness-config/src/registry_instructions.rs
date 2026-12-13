//! `context.instruction_files` row of the settings registry.
//!
//! Stored in `config.toml` as `[context] instruction_files = ["AGENTS.md", "PLED.md"]`
//! and edited in Settings as a comma-separated list of bare file names.

use pled_harness_types::Config;
use pled_harness_types::config::is_instruction_file_name;

use super::{ApplyMode, Clients, SettingEntry, SettingKind, ValidationError};

pub(super) const KEY: &str = "context.instruction_files";

pub(super) const ENTRY: SettingEntry = SettingEntry {
    dotted_key: KEY,
    label: "Instruction Files",
    description: "Comma-separated file names read as project instructions from the config directory and from the working directory and each of its ancestors\nAdd CLAUDE.md or GEMINI.md to load rules kept for those agents. Instructions are sent with every request, so every file costs tokens on each one.",
    section: "context",
    default_value: "AGENTS.md, PLED.md",
    kind: SettingKind::String,
    apply: ApplyMode::NextTurn,
    clients: Clients::Both,
};

/// Current list as a comma-separated string, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    (dotted_key == KEY).then(|| config.context.instruction_files.join(", "))
}

fn parse_csv(value: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// Validate a comma-separated candidate into a TOML array of file names; a
/// path is refused, an empty candidate loads no instruction file at all.
pub(super) fn validate(
    dotted_key: &str,
    candidate: &str,
) -> Option<Result<toml::Value, ValidationError>> {
    if dotted_key != KEY {
        return None;
    }
    let names = parse_csv(candidate);
    if let Some(bad) = names.iter().find(|name| !is_instruction_file_name(name)) {
        return Some(Err(ValidationError::InvalidInstructionFile {
            value: bad.clone(),
        }));
    }
    Some(Ok(toml::Value::Array(
        names.into_iter().map(toml::Value::String).collect(),
    )))
}

/// Apply `value` (array or comma-separated string) to `config.context.instruction_files`.
/// Entries that are not bare file names are dropped, as the loader would.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    if dotted_key != KEY {
        return false;
    }
    let names = match value {
        toml::Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str())
            .map(|s| s.trim().to_owned())
            .collect(),
        toml::Value::String(s) => parse_csv(s),
        _ => return true,
    };
    config.context.instruction_files = names
        .into_iter()
        .filter(|name| is_instruction_file_name(name))
        .collect();
    true
}

#[cfg(test)]
#[path = "registry_instructions_tests.rs"]
mod registry_instructions_tests;
