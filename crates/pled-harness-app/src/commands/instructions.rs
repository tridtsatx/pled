//! `/instructions [enable [<file name>|foreign ...]]`: which instruction files the session
//! reads, and the switch that loads the ones found for other agents. Enabling writes the
//! config through the frontend's settings path ([`UiCommand::EnableInstructions`]).

use pled_harness_config::toml;
use pled_harness_i18n::t;
use pled_harness_types::config::is_instruction_file_name;
use pled_harness_types::{Config, FOREIGN_INSTRUCTIONS_TARGET, ToastLevel};

use super::{CommandEffect, UiCommand};
use crate::state::ClientState;
use crate::state::transcript::TranscriptRender;

pub(super) fn run<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    arg: &str,
) -> Vec<CommandEffect> {
    let mut words = arg.split_whitespace();
    match words.next() {
        None => {
            let text = crate::state::instructions_status(&state.instructions, &state.cwd());
            state.push_notice(text);
            vec![]
        }
        Some("enable") => enable(state, words.collect()),
        Some(_) => {
            state.push_notice_with_level(ToastLevel::Warn, t!("app-cmd-instructions-usage"));
            vec![]
        }
    }
}

fn enable<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    targets: Vec<&str>,
) -> Vec<CommandEffect> {
    // No target named: everything the snapshot found unread.
    let found: Vec<&str> = state
        .instructions
        .disabled
        .iter()
        .map(|disabled| disabled.target.as_str())
        .collect();
    let targets = if targets.is_empty() { found } else { targets };
    if targets.is_empty() {
        state.push_notice_with_level(ToastLevel::Warn, t!("app-cmd-instructions-usage"));
        return vec![];
    }
    let mut files = Vec::new();
    let mut foreign = false;
    for target in targets {
        if target == FOREIGN_INSTRUCTIONS_TARGET {
            foreign = true;
        } else if is_instruction_file_name(target) {
            files.push(target.to_string());
        } else {
            state.push_notice_with_level(
                ToastLevel::Warn,
                t!("app-cmd-instructions-bad-name", name = target),
            );
            return vec![];
        }
    }
    vec![CommandEffect::Ui(UiCommand::EnableInstructions {
        files,
        foreign,
    })]
}

/// The config writes that enable `files` (added to `[context] instruction_files`) and, with
/// `foreign`, the formats of other agents.
pub fn enable_writes(
    config: &Config,
    files: &[String],
    foreign: bool,
) -> Vec<(&'static str, toml::Value)> {
    let mut writes = Vec::new();
    let mut names = config.context.instruction_files.clone();
    for file in files {
        if !names.contains(file) {
            names.push(file.clone());
        }
    }
    if names != config.context.instruction_files {
        writes.push((
            "context.instruction_files",
            toml::Value::Array(names.into_iter().map(toml::Value::String).collect()),
        ));
    }
    if foreign && !config.context.discover_foreign_instructions {
        writes.push((
            "context.discover_foreign_instructions",
            toml::Value::Boolean(true),
        ));
    }
    writes
}

/// What the confirmation names: the files and, when asked, the foreign formats.
pub fn enabled_summary(files: &[String], foreign: bool) -> String {
    let mut parts: Vec<String> = files.to_vec();
    if foreign {
        parts.push(t!("app-instructions-foreign-label"));
    }
    parts.join(", ")
}

#[cfg(test)]
#[path = "instructions_tests.rs"]
mod instructions_tests;
