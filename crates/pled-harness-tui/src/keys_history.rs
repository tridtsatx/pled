//! Keys for the `ctrl+r` history search. `keys::handle_key` routes every key
//! here while `Overlay::HistorySearch` is up — before the interrupt ladder,
//! so `ctrl+c` closes it like the Shift Shift search.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::binding::Action as KeyAction;
use crate::keys::Action;
use crate::state::{AppState, Focus, Overlay};
use crate::ui::history_search::HistorySearch;
use crate::ui::search::list_capacity;

#[cfg(test)]
#[path = "keys_history_tests.rs"]
mod keys_history_tests;

pub fn open(state: &mut AppState) -> Vec<Action> {
    log::debug!("open overlay: history search");
    let key = state.keymap.hint(KeyAction::HistorySearch);
    let search = HistorySearch::open(&state.input.history, key);
    state.focus = Focus::Overlay(Overlay::HistorySearch { search });
    state.dirty = true;
    vec![]
}

pub fn handle_key(state: &mut AppState, key: KeyEvent) -> Vec<Action> {
    let taken = std::mem::replace(&mut state.focus, Focus::Normal);
    let Focus::Overlay(Overlay::HistorySearch { mut search }) = taken else {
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
    // The opening key again steps to an older entry, as readline's does.
    let older = state.keymap.action_for(key) == Some(KeyAction::HistorySearch);
    let down = older || key.code == KeyCode::Down || (ctrl && key.code == KeyCode::Char('n'));
    match key.code {
        // Closing is leaving `focus` at `Normal`; the prompt is untouched.
        KeyCode::Esc => return vec![],
        KeyCode::Char('c') if ctrl => return vec![],
        KeyCode::Enter => {
            let text = search
                .selected_hit()
                .and_then(|hit| state.input.history.get(hit.index))
                .cloned();
            if let Some(text) = text {
                use_entry(state, text);
                return vec![];
            }
        }
        _ if up => search.move_by(-1, rows),
        _ if down => search.move_by(1, rows),
        KeyCode::PageUp => search.move_by(-(rows as isize), rows),
        KeyCode::PageDown => search.move_by(rows as isize, rows),
        // Both spellings of shift+tab arrive in the wild.
        KeyCode::Tab if !key.modifiers.contains(KeyModifiers::SHIFT) => search.cycle_kind(1),
        KeyCode::BackTab | KeyCode::Tab => search.cycle_kind(-1),
        KeyCode::Char('u') if ctrl => search.clear(),
        KeyCode::Backspace => search.pop(),
        KeyCode::Char(c) if bare => {
            let mut buf = [0u8; 4];
            search.push_str(c.encode_utf8(&mut buf));
        }
        _ => {}
    }
    state.focus = Focus::Overlay(Overlay::HistorySearch { search });
    vec![]
}

/// A bracketed paste while the overlay is up: the text joins the query.
pub(crate) fn paste(state: &mut AppState, text: &str) {
    if let Focus::Overlay(Overlay::HistorySearch { search }) = &mut state.focus {
        search.push_str(text);
        state.dirty = true;
    }
}

/// The entry replaces the prompt, cursor at its end — it is a recall, not a
/// draft being browsed, so ↑ starts over from the newest entry.
fn use_entry(state: &mut AppState, text: String) {
    let input = &mut state.input;
    input.cursor = text.chars().count();
    input.text = text;
    input.vert_goal = None;
    input.history_index = None;
    input.draft.clear();
    input.bash_history_index = None;
    input.bash_draft.clear();
    input.at_closed = false;
    input.bash_complete_closed = false;
}
