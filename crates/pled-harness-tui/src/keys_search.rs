//! Keys for the Shift Shift search (spec §3) and what Enter does per source.
//! `keys::handle_key` routes every key here while `Overlay::Search` is up —
//! before the interrupt ladder, so `ctrl+c` closes the search like a menu.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::keys::Action;
use crate::state::{AppState, Focus, Overlay};
use crate::ui::menu::{MenuId, MenuStack, MenuUiState, RowId};
use crate::ui::search::{SearchState, Target, list_capacity};

#[cfg(test)]
#[path = "keys_search_tests.rs"]
mod keys_search_tests;

/// Double Shift and `ctrl+,`: the search over the hub (spec §3).
pub fn open(state: &mut AppState) -> Vec<Action> {
    log::debug!("open overlay: search");
    let search = SearchState::open(state);
    state.focus = Focus::Overlay(Overlay::Search { search });
    state.dirty = true;
    vec![]
}

pub fn handle_key(state: &mut AppState, key: KeyEvent) -> Vec<Action> {
    let taken = std::mem::replace(&mut state.focus, Focus::Normal);
    let Focus::Overlay(Overlay::Search { mut search }) = taken else {
        state.focus = taken;
        return vec![];
    };
    state.dirty = true;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let bare = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let rows = list_capacity(state.rows);
    let up = key.code == KeyCode::Up || (ctrl && key.code == KeyCode::Char('p'));
    let down = key.code == KeyCode::Down || (ctrl && key.code == KeyCode::Char('n'));
    match key.code {
        // Closing is leaving `focus` at `Normal`.
        KeyCode::Esc => return vec![],
        KeyCode::Char('c') if ctrl => return vec![],
        KeyCode::Enter => {
            if let Some(target) = search.selected_hit().map(|hit| hit.target.clone()) {
                let level = matches!(target, Target::Menu(_) | Target::Key(_));
                let actions = activate(state, target);
                // A hub level keeps the search to go back to on Esc.
                if level && matches!(state.focus, Focus::Overlay(Overlay::Menu { .. })) {
                    state.search_return = Some(Box::new(search));
                }
                return actions;
            }
        }
        _ if up => search.move_by(-1, rows),
        _ if down => search.move_by(1, rows),
        KeyCode::PageUp => search.move_by(-(rows as isize), rows),
        KeyCode::PageDown => search.move_by(rows as isize, rows),
        KeyCode::Home => search.move_by(-(search.visible_len() as isize), rows),
        KeyCode::End => search.move_by(search.visible_len() as isize, rows),
        // Both spellings of shift+tab arrive in the wild.
        KeyCode::Tab if !key.modifiers.contains(KeyModifiers::SHIFT) => search.cycle_category(1),
        KeyCode::BackTab | KeyCode::Tab => search.cycle_category(-1),
        KeyCode::Char('u') if ctrl => search.clear(state),
        KeyCode::Backspace => search.pop(state),
        KeyCode::Char(c) if bare => search.push(c, state),
        _ => {}
    }
    state.focus = Focus::Overlay(Overlay::Search { search });
    vec![]
}

/// Something landed that the sources may read (a daemon event, a background
/// result): the open search collects them again on its next query change.
pub(crate) fn sources_changed(state: &mut AppState) {
    if let Focus::Overlay(Overlay::Search { search }) = &mut state.focus {
        search.sources_changed();
    }
}

/// The project file index was walked again, session-search hits landed, or
/// a session was deleted or renamed: the open search re-ranks now rather
/// than on the next keystroke (the answer arrives after the keystroke that
/// asked for it), keeping its query, category and selected target where
/// they still exist.
pub(crate) fn reindex(state: &mut AppState) {
    let taken = std::mem::replace(&mut state.focus, Focus::Normal);
    state.focus = match taken {
        Focus::Overlay(Overlay::Search { search }) => {
            let search = search.resume(state, list_capacity(state.rows));
            state.dirty = true;
            Focus::Overlay(Overlay::Search { search })
        }
        other => other,
    };
}

/// Esc on the last level of a hub level the search opened: back to that
/// search. Nothing happens when the level was not opened from the search.
pub(crate) fn return_from_level(state: &mut AppState) {
    if let Some(search) = state.search_return.take() {
        let search = (*search).resume(state, list_capacity(state.rows));
        state.focus = Focus::Overlay(Overlay::Search { search });
        state.dirty = true;
    }
}

/// A bracketed paste while the search is up: the text joins the query.
pub(crate) fn paste(state: &mut AppState, text: &str) {
    let taken = std::mem::replace(&mut state.focus, Focus::Normal);
    let Focus::Overlay(Overlay::Search { mut search }) = taken else {
        state.focus = taken;
        return;
    };
    search.push_str(text, state);
    state.focus = Focus::Overlay(Overlay::Search { search });
    state.dirty = true;
}

/// Enter on a hit (spec §3): the search closes and the source's own path
/// runs — the one `/command`, the settings screen, the theme and model
/// switches, the session resume and the menu levels already use.
pub(crate) fn activate(state: &mut AppState, target: Target) -> Vec<Action> {
    log::debug!("search: open {target:?}");
    state.search_recents.push(target.clone());
    state.focus = Focus::Normal;
    state.dirty = true;
    match target {
        Target::Command { name, insert: true } => {
            // In front of whatever is typed: the draft becomes the arguments.
            state.input.cursor = 0;
            state.input.insert_str(&format!("/{name} "));
            vec![]
        }
        Target::Command {
            name,
            insert: false,
        } => crate::commands::execute(state, &format!("/{name}")),
        Target::Setting(key) => {
            // The settings screen takes the key on open and lands on it.
            state.settings_focus_key = Some(key.to_string());
            crate::commands::execute(state, "/settings")
        }
        Target::Theme(name) => crate::commands::execute(state, &format!("/theme {name}")),
        Target::Model(route) => {
            let effort = state.clamp_effort(&route);
            state.model_switch_actions(route, effort, false)
        }
        Target::Session(id) => crate::ui::menu::sessions::resume(state, &id),
        Target::File(path) => {
            insert_at_ref(state, &path);
            vec![]
        }
        Target::Key(name) => {
            let actions = crate::keys_menu::open(state, MenuId::Keys);
            if let Focus::Overlay(Overlay::Menu { ui, .. }) = &mut state.focus {
                ui.cursor = RowId::new(name);
            }
            actions
        }
        Target::Menu(id) => crate::keys_menu::open(state, id),
        // The hub's own rows ignore the stack they are handed: they swap the
        // menu for a picker.
        Target::HubRow(id) => crate::ui::menu::root::on_row(
            state,
            &mut MenuStack::root(MenuId::Root),
            &mut MenuUiState::default(),
            &RowId::new(id),
        ),
    }
}

/// `@path ` at the prompt cursor, spaced off a word it would glue to.
fn insert_at_ref(state: &mut AppState, path: &str) {
    let before = state
        .input
        .cursor
        .checked_sub(1)
        .and_then(|i| state.input.text.chars().nth(i));
    let lead = if before.is_some_and(|c| !c.is_whitespace()) {
        " "
    } else {
        ""
    };
    state.input.insert_str(&format!("{lead}@{path} "));
    // A finished reference, not a completion in progress.
    state.input.at_closed = true;
}
