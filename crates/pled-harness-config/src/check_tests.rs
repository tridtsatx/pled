//! The config report: typos, no-op and deprecated keys, repairs.

use super::*;
use crate::parse_with_report;

fn report_of(text: &str) -> ConfigReport {
    parse_with_report(text).expect("parses").1
}

fn keys(report: &ConfigReport) -> Vec<&str> {
    report
        .issues
        .iter()
        .map(|issue| issue.key.as_str())
        .collect()
}

#[test]
fn a_clean_config_reports_nothing() {
    let report = report_of(
        "[ui]\nvim = true\n\n[context]\ncompaction_threshold = 0.8\n\n\
         [providers.local]\nbase_url = \"http://localhost:1/v1\"\n",
    );
    assert!(report.is_empty(), "{report:?}");
}

#[test]
fn a_typo_is_reported_with_its_path_and_the_key_it_meant() {
    let report = report_of("[ui]\nvimm = true\n\n[context]\ncompaction_treshold = 0.8\n");
    // Tables come out in key order.
    assert_eq!(keys(&report), ["context.compaction_treshold", "ui.vimm"]);
    assert!(
        report.issues[0]
            .to_string()
            .ends_with("did you mean context.compaction_threshold?"),
        "{:?}",
        report.issues[0]
    );
    assert_eq!(
        report.issues[1].kind.to_string(),
        "unknown key, ignored; did you mean ui.vim?"
    );
}

#[test]
fn an_unknown_key_far_from_any_known_one_has_no_suggestion() {
    let report = report_of("[ui]\nsomething_else_entirely = 1\n");
    assert_eq!(report.issues[0].key, "ui.something_else_entirely");
    assert_eq!(report.issues[0].kind.to_string(), "unknown key, ignored");
}

#[test]
fn map_sections_take_any_name_but_their_entries_are_checked() {
    let report = report_of(
        "[providers.my-proxy]\nbase_url = \"http://x/v1\"\napi_kye = \"k\"\n\n\
         [tools.bash]\nenabled = false\n",
    );
    assert_eq!(keys(&report), ["providers.my-proxy.api_kye"]);
}

#[test]
fn dead_and_deprecated_keys_are_reported_once_with_their_reason() {
    let report = report_of(
        "[limits]\nmax_tool_calls_per_turn = 5\n\n[agents]\ndefault_model = \"x\"\n\n\
         [provider]\nmax_concurrent = 4\n",
    );
    assert_eq!(
        keys(&report),
        [
            "agents.default_model",
            "provider.max_concurrent",
            "limits.max_tool_calls_per_turn"
        ]
    );
    assert_eq!(report.issues[2].kind, ConfigIssueKind::DeadLimit);
}

#[test]
fn an_out_of_range_value_is_reported_as_repaired() {
    let report = report_of("[context]\ncompaction_threshold = 7.0\n");
    assert_eq!(keys(&report), ["context.compaction_threshold"]);
    assert!(matches!(
        &report.issues[0].kind,
        ConfigIssueKind::Repaired {
            reason: ValidationError::FloatOutOfRange {
                value: 7.0,
                min: 0.1,
                max: 1.0
            },
            chosen: toml::Value::Float(1.0),
        }
    ));
}

#[test]
fn the_report_is_capped() {
    let text: String = (0..MAX_CONFIG_ISSUES + 5)
        .map(|i| format!("unknown_{i} = 1\n"))
        .collect();
    let report = report_of(&format!("[ui]\n{text}"));
    assert_eq!(report.issues.len(), MAX_CONFIG_ISSUES);
    assert_eq!(report.dropped, 5);
    assert_eq!(report.len(), MAX_CONFIG_ISSUES + 5);
}

#[test]
fn edit_distance_counts_single_char_edits() {
    assert_eq!(edit_distance("ui.vim", "ui.vim"), 0);
    assert_eq!(edit_distance("ui.vimm", "ui.vim"), 1);
    assert_eq!(edit_distance("ui.vmi", "ui.vim"), 2);
    assert_eq!(edit_distance("", "abc"), 3);
}

/// Every key the settings registry knows, set to a value of its kind, is a
/// key the schema knows: the check never calls a real setting unknown.
#[test]
fn every_registry_key_is_a_known_key() {
    let config = pled_harness_types::Config::default();
    let mut checked = 0;
    for entry in registry::all_settings() {
        if matches!(entry.kind, registry::SettingKind::Action { .. }) {
            continue;
        }
        let current = registry::read_value(&config, entry.dotted_key).unwrap_or_default();
        // An unset optional reads back empty: stand in a value of its kind.
        let current = match (current.is_empty(), entry.kind) {
            (true, registry::SettingKind::Integer { min, .. }) => min.to_string(),
            (true, registry::SettingKind::Float { min, .. }) => min.to_string(),
            (true, registry::SettingKind::Bool) => "false".to_string(),
            (true, registry::SettingKind::Enum { options }) => options[0].to_string(),
            _ => current,
        };
        let Ok(value) = registry::validate(entry.dotted_key, &current) else {
            continue;
        };
        let mut parts: Vec<&str> = entry.dotted_key.split('.').collect();
        let last = parts.pop().expect("dotted key");
        let mut root = toml::Table::new();
        let mut table = &mut root;
        for part in parts {
            table = table
                .entry(part)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
                .expect("a table on the way");
        }
        table.insert(last.to_string(), value);
        let text = toml::to_string(&root).expect("serializes");
        // A value the registry spells differently from the schema (a table
        // edited through a submenu) is not this test's business.
        let Ok((_, report)) = parse_with_report(&text) else {
            continue;
        };
        checked += 1;
        let unknown: Vec<_> = report
            .issues
            .iter()
            .filter(|issue| matches!(issue.kind, ConfigIssueKind::Unknown { .. }))
            .collect();
        assert!(unknown.is_empty(), "{}: {unknown:?}", entry.dotted_key);
    }
    assert!(checked > 50, "only {checked} registry keys checked");
}
