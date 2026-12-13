use pled_harness_types::{Config, DisabledInstructions, InstructionsInfo};

use super::{enable_writes, enabled_summary};
use crate::commands::{CommandEffect, UiCommand, execute};
use crate::state::ClientState;

fn state() -> ClientState {
    let dir = tempfile::tempdir().unwrap();
    ClientState::with_paths(
        Config::default(),
        "test".into(),
        pled_harness_config::Paths::under(dir.path()),
        false,
    )
}

fn enable_effect(files: &[&str], foreign: bool) -> Vec<CommandEffect> {
    vec![CommandEffect::Ui(UiCommand::EnableInstructions {
        files: files.iter().map(|f| f.to_string()).collect(),
        foreign,
    })]
}

#[test]
fn enable_names_the_files_and_the_foreign_formats() {
    let mut state = state();
    assert_eq!(
        execute(
            &mut state,
            "/instructions enable CLAUDE.md foreign GEMINI.md"
        ),
        enable_effect(&["CLAUDE.md", "GEMINI.md"], true)
    );
}

#[test]
fn enable_without_a_target_takes_what_the_snapshot_found() {
    let mut state = state();
    assert!(
        execute(&mut state, "/instructions enable").is_empty(),
        "nothing found, only usage"
    );
    state.instructions = InstructionsInfo {
        disabled: vec![
            DisabledInstructions {
                target: "CLAUDE.md".into(),
                found: vec![],
                count: 1,
            },
            DisabledInstructions {
                target: "foreign".into(),
                found: vec![],
                count: 2,
            },
        ],
        ..InstructionsInfo::default()
    };
    assert_eq!(
        execute(&mut state, "/instructions enable"),
        enable_effect(&["CLAUDE.md"], true)
    );
}

#[test]
fn a_path_is_refused_and_nothing_is_written() {
    let mut state = state();
    assert!(execute(&mut state, "/instructions enable ../x.md").is_empty());
    assert!(execute(&mut state, "/instructions bogus").is_empty());
}

#[test]
fn the_writes_extend_the_list_without_repeats() {
    let config = Config::default();
    let writes = enable_writes(&config, &["CLAUDE.md".into(), "AGENTS.md".into()], true);
    let keys: Vec<&str> = writes.iter().map(|(key, _)| *key).collect();
    assert_eq!(
        keys,
        [
            "context.instruction_files",
            "context.discover_foreign_instructions"
        ]
    );
    let list = writes[0].1.as_array().unwrap();
    let names: Vec<&str> = list.iter().filter_map(|v| v.as_str()).collect();
    assert_eq!(names, ["AGENTS.md", "PLED.md", "CLAUDE.md"]);
}

#[test]
fn an_already_enabled_target_writes_nothing() {
    let mut config = Config::default();
    config.context.discover_foreign_instructions = true;
    assert!(enable_writes(&config, &["AGENTS.md".into()], true).is_empty());
}

#[test]
fn the_summary_lists_files_then_the_foreign_label() {
    assert_eq!(enabled_summary(&["CLAUDE.md".into()], false), "CLAUDE.md");
    assert!(enabled_summary(&["CLAUDE.md".into()], true).starts_with("CLAUDE.md, "));
}
