use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pled_harness_types::Config;

use super::*;
use crate::keys::handle_key;

fn state() -> AppState {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 23);
    state.awaiting_snapshot = false;
    state.input.history = ["fix the test", "!cargo test", "explain"]
        .into_iter()
        .map(String::from)
        .collect();
    state
}

fn press(state: &mut AppState, code: KeyCode, mods: KeyModifiers) -> Vec<Action> {
    handle_key(state, KeyEvent::new(code, mods), Instant::now())
}

fn is_open(state: &AppState) -> bool {
    matches!(state.focus, Focus::Overlay(Overlay::HistorySearch { .. }))
}

#[test]
fn ctrl_r_opens_and_enter_puts_the_entry_into_the_prompt() {
    let mut state = state();
    state.input.insert_str("draft");
    press(&mut state, KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert!(is_open(&state));
    for c in "carg".chars() {
        press(&mut state, KeyCode::Char(c), KeyModifiers::NONE);
    }
    assert!(press(&mut state, KeyCode::Enter, KeyModifiers::NONE).is_empty());
    assert_eq!(state.focus, Focus::Normal);
    assert_eq!(state.input.text, "!cargo test");
    assert_eq!(state.input.cursor, "!cargo test".chars().count());
    assert_eq!(state.input.history_index, None);
}

#[test]
fn ctrl_r_again_steps_to_older_entries() {
    let mut state = state();
    press(&mut state, KeyCode::Char('r'), KeyModifiers::CONTROL);
    press(&mut state, KeyCode::Char('r'), KeyModifiers::CONTROL);
    press(&mut state, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.input.text, "!cargo test");
}

#[test]
fn esc_and_ctrl_c_close_without_touching_the_prompt() {
    for (code, mods) in [
        (KeyCode::Esc, KeyModifiers::NONE),
        (KeyCode::Char('c'), KeyModifiers::CONTROL),
    ] {
        let mut state = state();
        state.input.insert_str("draft");
        press(&mut state, KeyCode::Char('r'), KeyModifiers::CONTROL);
        press(&mut state, KeyCode::Char('x'), KeyModifiers::NONE);
        assert!(press(&mut state, code, mods).is_empty());
        assert_eq!(state.focus, Focus::Normal);
        assert_eq!(state.input.text, "draft");
    }
}

#[test]
fn paste_joins_the_query() {
    let mut state = state();
    press(&mut state, KeyCode::Char('r'), KeyModifiers::CONTROL);
    crate::paste::handle_paste(&mut state, "expl\nain".to_string(), Instant::now());
    let Focus::Overlay(Overlay::HistorySearch { search }) = &state.focus else {
        panic!("closed");
    };
    assert_eq!(search.query(), "expl ain");
}

#[test]
fn submissions_queue_for_the_history_file_and_deduplicate() {
    let mut state = state();
    state.input.insert_str("fix the test");
    state.input.take();
    assert_eq!(state.input.pending_history, ["fix the test"]);
    assert_eq!(
        state.input.history.iter().collect::<Vec<_>>(),
        ["!cargo test", "explain", "fix the test"]
    );
}

#[test]
fn seeding_puts_the_file_behind_this_run_and_feeds_bash_history() {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 23);
    state.input.insert_str("typed now");
    state.input.take();
    state
        .input
        .seed_history(vec!["old".into(), "!ls -la".into(), "typed now".into()]);
    assert_eq!(
        state.input.history.iter().collect::<Vec<_>>(),
        ["old", "!ls -la", "typed now"]
    );
    assert_eq!(
        state.input.bash_history.iter().collect::<Vec<_>>(),
        ["ls -la"]
    );
}
