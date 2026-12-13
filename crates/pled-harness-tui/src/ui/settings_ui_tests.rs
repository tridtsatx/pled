//! Opening the screen, and a change going all the way to the config file.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pled_harness_types::Config;
use tempfile::TempDir;

use super::*;

/// A state whose config writes land in a scratch directory.
fn state() -> (AppState, TempDir) {
    let dir = TempDir::new().expect("tempdir");
    let mut state = AppState::new(Config::default(), "0.1.0".into(), 120, 34);
    state.paths = pled_harness_config::Paths::under(dir.path());
    (state, dir)
}

fn area() -> Rect {
    Rect::new(1, 0, 118, 27)
}

fn press(state: &mut AppState, code: KeyCode, mods: KeyModifiers) -> SettingsResult {
    let Focus::Overlay(Overlay::Settings { ui }) = &mut state.focus else {
        panic!("the settings screen is not open: {:?}", state.focus);
    };
    let mut ui = std::mem::take(ui);
    let result = commit(state, &mut ui, KeyEvent::new(code, mods), area());
    if let Focus::Overlay(Overlay::Settings { ui: slot }) = &mut state.focus {
        *slot = ui;
    }
    result
}

fn enter(state: &mut AppState) -> SettingsResult {
    press(state, KeyCode::Enter, KeyModifiers::NONE)
}

fn selected(state: &AppState) -> Option<&'static str> {
    let Focus::Overlay(Overlay::Settings { ui }) = &state.focus else {
        return None;
    };
    ui.selected().map(|r| r.entry.dotted_key)
}

#[test]
fn open_consumes_the_focus_key() {
    let (mut state, _dir) = state();
    state.settings_focus_key = Some("context.keep_recent_turns".to_string());
    open(&mut state);
    assert_eq!(selected(&state), Some("context.keep_recent_turns"));
    assert!(state.settings_focus_key.is_none());
    // The next opening starts at the top again.
    state.focus = Focus::Normal;
    open(&mut state);
    assert_eq!(selected(&state), Some("theme.name"));
}

#[test]
fn slash_settings_config_and_the_hub_row_open_the_same_screen() {
    for command in ["/settings", "/config"] {
        let (mut state, _dir) = state();
        crate::commands::execute(&mut state, command);
        assert!(
            matches!(state.focus, Focus::Overlay(Overlay::Settings { .. })),
            "{command}: {:?}",
            state.focus
        );
    }
    let (mut state, _dir) = state();
    let mut stack = crate::ui::menu::MenuStack::root(crate::ui::menu::MenuId::Root);
    let mut ui = crate::ui::menu::MenuUiState::default();
    crate::ui::menu::root::on_row(
        &mut state,
        &mut stack,
        &mut ui,
        &crate::ui::menu::RowId::new("settings"),
    );
    assert!(matches!(
        state.focus,
        Focus::Overlay(Overlay::Settings { .. })
    ));
}

#[test]
fn a_toggle_saves_to_the_config_file_at_once() {
    let (mut state, _dir) = state();
    state.settings_focus_key = Some("ui.vim".to_string());
    open(&mut state);
    assert_eq!(enter(&mut state), SettingsResult::Stay(vec![]));
    assert!(state.config.ui.vim);
    let saved = pled_harness_config::load(&state.paths).expect("config reloads");
    assert!(saved.ui.vim);
    // ctrl+r takes it back out of the file.
    press(&mut state, KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert!(!state.config.ui.vim);
    assert!(
        !pled_harness_config::load(&state.paths)
            .expect("reload")
            .ui
            .vim
    );
}

#[test]
fn an_enum_cycles_and_saves() {
    let (mut state, _dir) = state();
    state.settings_focus_key = Some("ui.agent_view".to_string());
    open(&mut state);
    enter(&mut state);
    let saved = pled_harness_config::load(&state.paths).expect("config reloads");
    assert_eq!(saved.ui.agent_view.as_str(), "panel");
    assert_eq!(state.config.ui.agent_view.as_str(), "panel");
}

#[test]
fn a_typed_number_saves_after_validation() {
    let (mut state, _dir) = state();
    state.settings_focus_key = Some("agents.max_turns".to_string());
    open(&mut state);
    enter(&mut state);
    press(&mut state, KeyCode::Char('u'), KeyModifiers::CONTROL);
    press(&mut state, KeyCode::Char('4'), KeyModifiers::NONE);
    press(&mut state, KeyCode::Char('2'), KeyModifiers::NONE);
    enter(&mut state);
    assert_eq!(state.config.agents.max_turns, 42);
    let saved = pled_harness_config::load(&state.paths).expect("config reloads");
    assert_eq!(saved.agents.max_turns, 42);
}

fn type_text(state: &mut AppState, text: &str) {
    for c in text.chars() {
        press(state, KeyCode::Char(c), KeyModifiers::NONE);
    }
}

#[test]
fn fusion_saves_as_a_table_and_the_config_still_loads() {
    let (mut state, _dir) = state();
    state.settings_focus_key = Some("ui.fusion".to_string());
    open(&mut state);
    let want = Some(pled_harness_types::config::FusionConfig {
        planner: "anthropic/claude-opus-5-5".to_string(),
        implementer: "openai/gpt-5.5".to_string(),
    });

    enter(&mut state);
    type_text(&mut state, "anthropic/claude-opus-5-5 -> openai/gpt-5.5");
    enter(&mut state);
    assert_eq!(state.config.ui.fusion, want);
    let saved = pled_harness_config::load(&state.paths).expect("a config with fusion loads");
    assert_eq!(saved.ui.fusion, want);

    // Enter on the unchanged value keeps the pair.
    enter(&mut state);
    enter(&mut state);
    assert_eq!(state.config.ui.fusion, want);
    assert_eq!(
        pled_harness_config::load(&state.paths)
            .expect("reload")
            .ui
            .fusion,
        want
    );

    // Half a pair is refused: nothing is written, the input stays open.
    enter(&mut state);
    press(&mut state, KeyCode::Char('u'), KeyModifiers::CONTROL);
    type_text(&mut state, "openai/gpt-5.5");
    enter(&mut state);
    let Focus::Overlay(Overlay::Settings { ui }) = &state.focus else {
        panic!("the settings screen closed");
    };
    assert_eq!(
        ui.editing().map(|(buffer, _)| buffer),
        Some("openai/gpt-5.5")
    );
    assert!(ui.error().is_some_and(|e| e.contains("fusion")));
    assert_eq!(state.config.ui.fusion, want);
    assert_eq!(
        pled_harness_config::load(&state.paths)
            .expect("reload")
            .ui
            .fusion,
        want
    );

    // Cleared, the key leaves the file: fusion off, and the file still loads.
    press(&mut state, KeyCode::Char('u'), KeyModifiers::CONTROL);
    enter(&mut state);
    assert!(state.config.ui.fusion.is_none());
    let saved = pled_harness_config::load(&state.paths).expect("reload after clearing");
    assert!(saved.ui.fusion.is_none());
}

#[test]
fn esc_closes() {
    let (mut state, _dir) = state();
    open(&mut state);
    assert_eq!(
        press(&mut state, KeyCode::Esc, KeyModifiers::NONE),
        SettingsResult::Close
    );
}
