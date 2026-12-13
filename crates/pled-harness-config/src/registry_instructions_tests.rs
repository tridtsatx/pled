use pled_harness_types::Config;

use super::{ENTRY, KEY};
use crate::registry::{
    SettingsTab, ValidationError, apply_to_config, find_entry, placement, read_value,
    reset_in_config, validate, validate_config,
};

#[test]
fn instruction_files_is_registered_and_placed_on_the_context_tab() {
    assert_eq!(find_entry(KEY), Some(&ENTRY));
    assert_eq!(placement(KEY).expect("placed").tab, SettingsTab::Context);
    let cfg = Config::default();
    assert_eq!(read_value(&cfg, KEY).as_deref(), Some("AGENTS.md, PLED.md"));
    assert!(validate_config(&cfg).is_ok());
}

#[test]
fn instruction_files_round_trips_through_validate_apply_and_reset() {
    let mut cfg = Config::default();
    let parsed = validate(KEY, " AGENTS.md , CLAUDE.md,CLAUDE.md, ").unwrap();
    assert_eq!(
        parsed,
        toml::Value::Array(vec![
            toml::Value::String("AGENTS.md".into()),
            toml::Value::String("CLAUDE.md".into()),
        ])
    );
    apply_to_config(&mut cfg, KEY, &parsed);
    assert_eq!(cfg.context.instruction_files, ["AGENTS.md", "CLAUDE.md"]);
    assert_eq!(
        read_value(&cfg, KEY).as_deref(),
        Some("AGENTS.md, CLAUDE.md")
    );

    apply_to_config(&mut cfg, KEY, &validate(KEY, "").unwrap());
    assert!(cfg.context.instruction_files.is_empty());

    reset_in_config(&mut cfg, KEY);
    assert_eq!(cfg.context.instruction_files, ["AGENTS.md", "PLED.md"]);
}

#[test]
fn a_path_is_not_an_instruction_file_name() {
    for bad in ["../x.md", "docs/RULES.md", "a\\b.md", ".."] {
        assert_eq!(
            validate(KEY, &format!("AGENTS.md, {bad}")),
            Err(ValidationError::InvalidInstructionFile { value: bad.into() })
        );
    }
}

#[test]
fn applying_a_hand_written_array_drops_paths() {
    let mut cfg = Config::default();
    let value = toml::Value::Array(vec![
        toml::Value::String("../x.md".into()),
        toml::Value::String("GEMINI.md".into()),
    ]);
    apply_to_config(&mut cfg, KEY, &value);
    assert_eq!(cfg.context.instruction_files, ["GEMINI.md"]);
}

#[test]
fn an_old_config_keeps_working() {
    let cfg: Config = toml::from_str("[context]\ndiscover_foreign_instructions = true\n").unwrap();
    assert!(cfg.context.discover_foreign_instructions);
    assert_eq!(cfg.context.instruction_files, ["AGENTS.md", "PLED.md"]);
    let untouched: Config = toml::from_str("").unwrap();
    assert!(!untouched.context.discover_foreign_instructions);
}
