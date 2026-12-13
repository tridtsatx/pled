//! The search's entries, keys and Enter action per source (spec §3).

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, ModifierKeyCode};
use pled_harness_types::{
    Attach, Config, Effort, ModelInfo, ModelRoute, Request, SessionId, SessionMeta,
};

use super::*;
use crate::keys::handle_key;
use crate::ui::menu::MenuId;
use crate::ui::search::Category;

fn session(id: &str) -> SessionMeta {
    SessionMeta {
        name: Some(format!("session {id}")),
        effort: Effort::High,
        mode: pled_harness_types::Mode::Build,
        ..SessionMeta::new(
            SessionId::new(id),
            std::path::PathBuf::from("/repo/codeapp"),
            ModelRoute::new("p", "a"),
        )
    }
}

/// A state attached to `here` on `p/a`, with config writes in a temp dir.
fn state() -> (AppState, tempfile::TempDir) {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 23);
    let dir = tempfile::tempdir().expect("tempdir");
    state.paths = pled_harness_config::Paths::under(dir.path());
    state.awaiting_snapshot = false;
    state.meta = Some(session("here"));
    state.sessions = vec![session("here"), session("there")];
    state.models = vec![ModelInfo {
        route: ModelRoute::new("p", "b"),
        display_name: "Model B".into(),
        ..Default::default()
    }];
    (state, dir)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn press(state: &mut AppState, event: KeyEvent) -> Vec<Action> {
    handle_key(state, event, Instant::now())
}

fn typed(state: &mut AppState, text: &str) {
    for c in text.chars() {
        press(state, key(KeyCode::Char(c)));
    }
}

fn search(state: &AppState) -> &SearchState {
    match &state.focus {
        Focus::Overlay(Overlay::Search { search }) => search,
        other => panic!("expected the search, got {other:?}"),
    }
}

fn menu_id(state: &AppState) -> Option<MenuId> {
    match &state.focus {
        Focus::Overlay(Overlay::Menu { stack, .. }) => stack.current().map(|l| l.id),
        _ => None,
    }
}

#[test]
fn double_shift_opens_the_search() {
    let (mut state, _dir) = state();
    let shift = KeyEvent::new_with_kind(
        KeyCode::Modifier(ModifierKeyCode::LeftShift),
        KeyModifiers::SHIFT,
        KeyEventKind::Press,
    );
    let t = Instant::now();
    handle_key(&mut state, shift, t);
    assert_eq!(state.focus, Focus::Normal);
    handle_key(&mut state, shift, t + Duration::from_millis(200));
    assert_eq!(search(&state).visible_len(), 14);
}

#[test]
fn ctrl_comma_opens_the_search_and_esc_or_ctrl_c_close_it() {
    let (mut state, _dir) = state();
    press(&mut state, ctrl(','));
    assert_eq!(search(&state).query(), "");
    press(&mut state, key(KeyCode::Esc));
    assert_eq!(state.focus, Focus::Normal);

    press(&mut state, ctrl(','));
    typed(&mut state, "xyz");
    // ctrl+c closes the search; it is not an interrupt here.
    assert!(press(&mut state, ctrl('c')).is_empty());
    assert_eq!(state.focus, Focus::Normal);
    assert!(state.input.text.is_empty(), "typing leaked into the prompt");
}

#[test]
fn typing_ranks_tab_filters_and_ctrl_u_clears() {
    let (mut state, _dir) = state();
    press(&mut state, ctrl(','));
    typed(&mut state, "theme");
    assert_eq!(search(&state).query(), "theme");
    assert_eq!(
        search(&state).selected_hit().map(|h| h.label.as_str()),
        Some("/theme")
    );
    press(&mut state, key(KeyCode::Tab));
    press(&mut state, key(KeyCode::Tab));
    assert_eq!(search(&state).category(), Some(Category::Setting));
    assert!(
        search(&state)
            .visible()
            .all(|h| h.target.category() == Category::Setting)
    );
    press(&mut state, key(KeyCode::BackTab));
    assert_eq!(search(&state).category(), Some(Category::Command));
    press(&mut state, key(KeyCode::Down));
    press(&mut state, key(KeyCode::Backspace));
    assert_eq!(search(&state).query(), "them");
    assert_eq!(
        search(&state).selected(),
        0,
        "a re-rank resets the selection"
    );
    press(&mut state, ctrl('u'));
    assert_eq!(search(&state).query(), "");
    assert_eq!(search(&state).visible_len(), 14);
}

#[test]
fn enter_runs_the_selected_hit_and_remembers_it() {
    let (mut state, _dir) = state();
    press(&mut state, ctrl(','));
    typed(&mut state, "plugins");
    press(&mut state, key(KeyCode::Enter));
    assert_eq!(menu_id(&state), Some(MenuId::Plugins));
    // Reopened with an empty query, the last pick leads the list.
    state.focus = Focus::Normal;
    press(&mut state, ctrl(','));
    let first = search(&state).selected_hit().map(|h| h.target.clone());
    assert_eq!(
        first,
        Some(Target::Command {
            name: "plugins".into(),
            insert: false
        })
    );
    assert_eq!(search(&state).visible_len(), 15);
}

#[test]
fn a_paste_joins_the_query() {
    let (mut state, _dir) = state();
    press(&mut state, ctrl(','));
    crate::paste::handle_paste(&mut state, "the\nme".into(), Instant::now());
    assert_eq!(search(&state).query(), "the me");
}

// ─── Enter per source ───────────────────────────────────────────────────────

#[test]
fn a_command_runs() {
    let (mut state, _dir) = state();
    activate(
        &mut state,
        Target::Command {
            name: "theme".into(),
            insert: false,
        },
    );
    assert!(matches!(
        state.focus,
        Focus::Overlay(Overlay::ThemePicker { .. })
    ));
}

#[test]
fn a_command_that_needs_arguments_lands_in_front_of_the_draft() {
    let (mut state, _dir) = state();
    state.input.insert_str("ship it");
    let actions = activate(
        &mut state,
        Target::Command {
            name: "deploy".into(),
            insert: true,
        },
    );
    assert!(actions.is_empty());
    assert_eq!(state.focus, Focus::Normal);
    assert_eq!(state.input.text, "/deploy ship it");
    assert_eq!(state.input.cursor, "/deploy ".len());
}

#[test]
fn a_setting_opens_the_settings_screen_on_its_key() {
    let (mut state, _dir) = state();
    activate(&mut state, Target::Setting("ui.vim"));
    // The screen took the key on open and landed on its row.
    let Focus::Overlay(Overlay::Settings { ui }) = &state.focus else {
        panic!("expected the settings screen, got {:?}", state.focus);
    };
    assert_eq!(
        ui.selected().map(|row| row.entry.dotted_key),
        Some("ui.vim")
    );
    assert!(state.settings_focus_key.is_none());
}

#[test]
fn a_theme_is_applied() {
    let (mut state, _dir) = state();
    activate(&mut state, Target::Theme("gruvbox-dark".into()));
    assert_eq!(state.config.theme.name, "gruvbox-dark");
    assert_eq!(state.focus, Focus::Normal);
}

#[test]
fn a_model_switches_the_session() {
    let (mut state, _dir) = state();
    let actions = activate(&mut state, Target::Model(ModelRoute::new("p", "b")));
    assert_eq!(
        actions,
        vec![Action::Send(Request::SetModel(ModelRoute::new("p", "b")))]
    );
}

#[test]
fn a_session_is_resumed_and_the_current_one_is_left_alone() {
    let (mut state, _dir) = state();
    let actions = activate(&mut state, Target::Session("there".into()));
    assert_eq!(
        actions,
        vec![Action::SwitchSession {
            attach: Attach::Resume {
                session: SessionId::new("there"),
            },
        }]
    );
    let (mut state, _dir) = self::state();
    assert!(activate(&mut state, Target::Session("here".into())).is_empty());
}

#[test]
fn a_file_becomes_an_at_reference() {
    let (mut state, _dir) = state();
    activate(&mut state, Target::File("src/a.rs".into()));
    assert_eq!(state.input.text, "@src/a.rs ");
    // Spaced off the word before the cursor.
    let (mut state, _dir) = self::state();
    state.input.insert_str("look at");
    activate(&mut state, Target::File("src/a.rs".into()));
    assert_eq!(state.input.text, "look at @src/a.rs ");
    assert!(state.input.at_closed);
}

#[test]
fn a_key_opens_the_keybindings_level_on_its_row() {
    let (mut state, _dir) = state();
    activate(&mut state, Target::Key("session_picker"));
    match &state.focus {
        Focus::Overlay(Overlay::Menu { stack, ui }) => {
            assert_eq!(stack.current().map(|l| l.id), Some(MenuId::Keys));
            assert_eq!(ui.cursor, RowId::new("session_picker"));
        }
        other => panic!("expected the Keys menu, got {other:?}"),
    }
}

#[test]
fn hub_items_keep_their_actions() {
    let (mut state, _dir) = state();
    activate(&mut state, Target::Menu(MenuId::Git));
    assert_eq!(menu_id(&state), Some(MenuId::Git));
    let (mut state, _dir) = self::state();
    activate(&mut state, Target::HubRow("theme".into()));
    assert!(matches!(
        state.focus,
        Focus::Overlay(Overlay::ThemePicker { .. })
    ));
    let (mut state, _dir) = self::state();
    activate(&mut state, Target::HubRow("model".into()));
    assert!(matches!(
        state.focus,
        Focus::Overlay(Overlay::ModelPalette { .. })
    ));
}

#[test]
fn the_title_names_the_key_that_opens_the_search() {
    let (mut state, _dir) = state();
    // No Shift event seen yet: the gesture is not known to work.
    press(&mut state, ctrl(','));
    assert_eq!(search(&state).key(), Some("ctrl+,"));
    press(&mut state, key(KeyCode::Esc));
    let shift = KeyEvent::new_with_kind(
        KeyCode::Modifier(ModifierKeyCode::LeftShift),
        KeyModifiers::SHIFT,
        KeyEventKind::Press,
    );
    handle_key(&mut state, shift, Instant::now());
    press(&mut state, ctrl(','));
    assert_eq!(search(&state).key(), Some("shift shift"));
}

/// Down to `target` in the open search, then Enter.
fn open_hit(state: &mut AppState, target: &Target) {
    let at = search(state)
        .visible()
        .position(|h| &h.target == target)
        .unwrap_or_else(|| panic!("{target:?} not listed"));
    for _ in 0..at {
        press(state, key(KeyCode::Down));
    }
    press(state, key(KeyCode::Enter));
}

#[test]
fn esc_from_a_hub_level_goes_back_to_the_search() {
    let (mut state, _dir) = state();
    press(&mut state, ctrl(','));
    open_hit(&mut state, &Target::Menu(MenuId::Git));
    assert_eq!(menu_id(&state), Some(MenuId::Git));
    assert!(state.search_return.is_some());
    press(&mut state, key(KeyCode::Esc));
    // Back on the row it opened.
    assert_eq!(
        search(&state).selected_hit().map(|h| h.target.clone()),
        Some(Target::Menu(MenuId::Git))
    );
    assert!(state.search_return.is_none());
    press(&mut state, key(KeyCode::Esc));
    assert_eq!(state.focus, Focus::Normal);

    // A query survives the round trip.
    press(&mut state, ctrl(','));
    typed(&mut state, "keybindings");
    open_hit(&mut state, &Target::Menu(MenuId::Keys));
    assert_eq!(menu_id(&state), Some(MenuId::Keys));
    press(&mut state, key(KeyCode::Esc));
    assert_eq!(search(&state).query(), "keybindings");

    // ctrl+c closes the level outright.
    open_hit(&mut state, &Target::Menu(MenuId::Keys));
    press(&mut state, ctrl('c'));
    assert_eq!(state.focus, Focus::Normal);
    assert!(state.search_return.is_none());
    // A level opened directly closes on Esc as before.
    crate::keys_menu::open(&mut state, MenuId::Git);
    press(&mut state, key(KeyCode::Esc));
    assert_eq!(state.focus, Focus::Normal);
}

#[test]
fn candidates_are_collected_on_open_and_again_after_a_source_changed() {
    let (mut state, _dir) = state();
    press(&mut state, ctrl(','));
    state.models.push(ModelInfo {
        route: ModelRoute::new("p", "zeta"),
        display_name: "Zeta Model".into(),
        ..Default::default()
    });
    let zeta = |state: &AppState| {
        search(state)
            .visible()
            .any(|h| h.target == Target::Model(ModelRoute::new("p", "zeta")))
    };
    typed(&mut state, "zeta");
    assert!(!zeta(&state), "re-read without an event");
    // Something landing marks the sources stale; the next keystroke re-reads.
    sources_changed(&mut state);
    press(&mut state, key(KeyCode::Backspace));
    typed(&mut state, "a");
    assert!(zeta(&state));
}
