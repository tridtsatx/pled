//! The config notice: its text, its cap, and showing it once per change.

use pled_harness_types::{Config, TranscriptKind};

use super::*;
use crate::state::transcript::CellKind;

fn report(text: &str) -> pled_harness_config::ConfigReport {
    pled_harness_config::parse_with_report(text)
        .expect("parses")
        .1
}

fn notices(state: &ClientState) -> Vec<String> {
    state
        .transcript
        .cells
        .iter()
        .filter_map(|cell| match &cell.kind {
            CellKind::Item(TranscriptKind::Notice { text, .. }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_clean_config_says_nothing() {
    assert_eq!(config_notice(&report("[ui]\nauto_copy = true\n")), None);
}

#[test]
fn the_notice_names_each_key_and_what_it_meant() {
    let text = config_notice(&report("[ui]\nauto_coppy = true\n")).expect("an issue");
    assert_eq!(
        text,
        "config: 1 issue · ignored or repaired\n\
         ui.auto_coppy: unknown key, ignored; did you mean ui.auto_copy?"
    );
}

#[test]
fn a_long_report_is_cut_with_a_count() {
    let keys: String = (0..12).map(|i| format!("nope_{i} = 1\n")).collect();
    let text = config_notice(&report(&format!("[ui]\n{keys}"))).expect("issues");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "config: 12 issues · ignored or repaired");
    assert_eq!(lines.len(), 1 + CONFIG_NOTICE_MAX_LINES + 1);
    assert_eq!(lines.last(), Some(&"4 more not shown"));
}

#[test]
fn an_attach_repeats_the_notice_only_once_it_changed() {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    let first = report("[ui]\nauto_coppy = true\n");
    state.show_config_notice(Ok(first.clone()));
    state.show_config_notice(Ok(first.clone()));
    assert_eq!(notices(&state).len(), 1);

    // Fixed: nothing to say, and the same typo again later is news again.
    state.show_config_notice(Ok(Default::default()));
    state.show_config_notice(Ok(first));
    assert_eq!(notices(&state).len(), 2);
}
