//! Audit #2: `/command` and `!cmd` typed during a turn run as commands.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pled_harness_types::Config;

use super::*;
use crate::keys::handle_key;
use crate::state::{Focus, Overlay};

fn busy_with(text: &str) -> AppState {
    let mut state = AppState::new(Config::default(), "0.1.0".into(), 120, 34);
    state.awaiting_snapshot = false;
    state.turn_active = true;
    state.input.insert_str(text);
    state
}

fn enter(state: &mut AppState) -> Vec<Action> {
    handle_key(
        state,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        Instant::now(),
    )
}

#[test]
fn a_slash_command_during_a_turn_runs_now_and_queues_nothing() {
    let mut state = busy_with("/help");
    enter(&mut state);
    assert!(
        matches!(state.focus, Focus::Overlay(Overlay::Menu { .. })),
        "{:?}",
        state.focus
    );
    assert!(state.input.prompt_queue.is_empty());
    assert!(state.input.is_empty());
}

#[test]
fn a_bang_command_during_a_turn_runs_now() {
    let mut state = busy_with("!git status");
    let actions = enter(&mut state);
    assert_eq!(
        actions,
        vec![Action::RunBashCaptured {
            command: "git status".into()
        }]
    );
    assert!(state.input.prompt_queue.is_empty());
}

#[test]
fn plain_prompts_and_unknown_slashes_still_queue() {
    for text in ["fix the footer", "/usr/lib is slow on this box"] {
        let mut state = busy_with(text);
        assert!(enter(&mut state).is_empty());
        assert_eq!(state.input.prompt_queue.len(), 1, "{text}");
        assert_eq!(state.input.prompt_queue[0], text);
    }
}
