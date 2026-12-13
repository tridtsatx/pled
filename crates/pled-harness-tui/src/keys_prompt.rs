//! The prompt box's helpers for the key handler: the completion popups'
//! selection and accept, and the input's geometry for multi-line movement.

use crate::state::AppState;
use crate::ui::popup::{AcceptedCompletion, PopupId};

pub(crate) fn move_popup_selection(state: &mut AppState, delta: i32) -> bool {
    let Some((id, total)) =
        crate::ui::popup::resolve_current(state).map(|popup| (popup.id(), popup.window().total))
    else {
        return false;
    };
    if total == 0 {
        return false;
    }
    let current = match id {
        PopupId::At => state.input.at_index % total,
        PopupId::Bash => state.input.bash_complete_index % total,
        PopupId::Slash => state.input.slash_index % total,
        PopupId::PromptQueue
        | PopupId::Menu
        | PopupId::EffortPicker
        | PopupId::ModePicker
        | PopupId::QuestionPicker
        | PopupId::ThemePicker
        | PopupId::Analyze
        | PopupId::Settings
        | PopupId::ModelPalette
        | PopupId::Search
        | PopupId::HistorySearch
        | PopupId::RailOverlay => return false,
    };
    let next = if delta < 0 {
        (current + total - 1) % total
    } else {
        (current + 1) % total
    };
    match id {
        PopupId::At => state.input.at_index = next,
        PopupId::Bash => state.input.bash_complete_index = next,
        PopupId::Slash => state.input.slash_index = next,
        _ => {}
    }
    true
}

pub(crate) fn accept_completion(state: &mut AppState, accepted: AcceptedCompletion) {
    match accepted {
        AcceptedCompletion::At {
            at_byte_index,
            cursor_byte,
            candidate,
        } => {
            let prefix = state.input.text[..at_byte_index].to_string();
            let suffix = state.input.text[cursor_byte..].to_string();
            let insert = format!("@{}", candidate.path);
            state.input.text = format!("{prefix}{insert}{suffix}");
            state.input.cursor = prefix.chars().count() + insert.chars().count();
            state.input.vert_goal = None;
            if candidate.is_dir {
                state.input.at_closed = false;
                state.input.at_index = 0;
            } else {
                state.input.insert_char(' ');
                state.input.at_closed = true;
            }
        }
        AcceptedCompletion::Bash { replacement } => {
            state.input.text = format!("!{replacement}");
            state.input.cursor = state.input.text.chars().count();
            state.input.vert_goal = None;
        }
        AcceptedCompletion::Slash { name } => {
            state.input.text = format!("/{name} ");
            state.input.cursor = state.input.text.chars().count();
            state.input.vert_goal = None;
            state.input.slash_index = 0;
        }
    }
}

/// (width, height) of the prompt input rect, recomputed from `state.cols`/`rows`
/// the same way `layout::compute` derives it — key handling has no frame layout.
pub(crate) fn input_view_size(state: &AppState) -> (u16, u16) {
    let input = crate::layout::current(state).input;
    (input.width, input.height)
}

/// Max vertical scroll offset for a multi-line prompt (spec §4): total wrapped
/// lines minus the rows actually visible in the input rect.
pub(crate) fn input_max_scroll(state: &AppState) -> usize {
    let (w, h) = input_view_size(state);
    state.input.wrap_lines(w).len().saturating_sub(h as usize)
}
