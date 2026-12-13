//! What the `Sessions` level does: `enter` (resume, or the next page),
//! rename and delete, and [`wants`] — the list and message-search requests
//! the deferred pass sends for whatever is on screen.

use pled_harness_i18n::t;
use pled_harness_types::{Attach, Request, SessionId, TITLE_MAX_CHARS};

use crate::keys::Action;
use crate::state::{AppState, Focus, Overlay};

use super::model::RowId;
use super::sessions::{DELETE_KEY, MORE_ROW, RENAME_KEY, find, list_request, scope, session_of};
use super::stack::MenuStack;
use super::view::{MenuAction, MenuId, MenuMode, MenuUiState, StatusLine};

/// Message-search hits asked for per query — a screenful; the search
/// overlay caps each category at fifty anyway.
const SEARCH_LIMIT: u32 = 20;

/// `enter` — resume the session (§5.6): the stack drains so the menu
/// closes like the legacy picker did, then `Attach::Resume` goes out. On the
/// paging row it asks for the next page instead.
pub(crate) fn on_row(
    state: &mut AppState,
    stack: &mut MenuStack,
    ui: &mut MenuUiState,
    row: &RowId,
) -> Vec<Action> {
    if row.as_str() == MORE_ROW {
        let scope = scope(state, ui);
        return match state.session_list.next.clone() {
            Some(next) if state.session_list.holds(scope.as_deref()) => {
                vec![Action::Send(list_request(scope, Some(next)))]
            }
            _ => vec![],
        };
    }
    let id = session_of(row);
    // The row came from this list a frame ago; a refresh may have dropped
    // it — resuming an id the daemon no longer lists is not a thing.
    if find(state, id).is_none() {
        return vec![];
    }
    log::debug!("close menu: Sessions → resume {id}");
    while stack.pop().is_some() {}
    resume(state, id)
}

/// Resume session `id` through `Attach::Resume` — the Sessions level's
/// `enter` and the search's session hits (spec §3).
pub(crate) fn resume(state: &mut AppState, id: &str) -> Vec<Action> {
    // Already on screen: re-attaching would only flash "connecting" and
    // rebuild what is already here.
    if state
        .meta
        .as_ref()
        .is_some_and(|meta| meta.id.as_str() == id)
    {
        return vec![];
    }
    let attach = Attach::Resume {
        session: SessionId::new(id),
    };
    state.leave_active_slot();
    state.begin_attach(attach.clone());
    vec![Action::SwitchSession { attach }]
}

/// `ctrl+r` opens the inline rename on the row; `ctrl+x` arms the delete,
/// and a second `ctrl+x` on the same session sends it. Moving away leaves
/// the arm unseen and harmless: only the armed session can be deleted, and
/// its warning shows again whenever the cursor is back on it.
pub(crate) fn on_action(
    state: &mut AppState,
    ui: &mut MenuUiState,
    action: &MenuAction,
    row: Option<&RowId>,
) -> Vec<Action> {
    let Some(meta) = row.and_then(|r| find(state, session_of(r))).cloned() else {
        return vec![];
    };
    if action.key == RENAME_KEY {
        let buffer = meta.title();
        ui.mode = MenuMode::Edit {
            cursor: buffer.chars().count(),
            buffer,
        };
        ui.status = None;
        return vec![];
    }
    if action.key != DELETE_KEY {
        return vec![];
    }
    if state.session_list.confirm_delete.as_ref() == Some(&meta.id) {
        state.session_list.confirm_delete = None;
        return vec![Action::Send(Request::DeleteSession { session: meta.id })];
    }
    state.session_list.confirm_delete = Some(meta.id);
    // A parked status (a rename's error) would hide the warning.
    ui.status = None;
    vec![]
}

/// `enter` in the rename box. A name over the wire cap keeps the editor
/// open with the reason; an untouched first-prompt title sends nothing (it
/// would only pin today's derived title as a name); a blank one clears the
/// name, back to the first-prompt title.
pub(crate) fn on_edit(
    state: &mut AppState,
    ui: &mut MenuUiState,
    row: &RowId,
    buffer: String,
    cursor: usize,
) -> Vec<Action> {
    let Some(meta) = find(state, session_of(row)) else {
        return vec![];
    };
    let name = buffer.trim();
    if name.chars().count() > TITLE_MAX_CHARS {
        ui.status = Some(StatusLine::error(t!(
            "tui-menu-sessions-name-too-long",
            max = TITLE_MAX_CHARS
        )));
        ui.mode = MenuMode::Edit { buffer, cursor };
        return vec![];
    }
    let unchanged = match &meta.name {
        Some(current) => current == name,
        None => meta.title() == name,
    };
    if unchanged {
        return vec![];
    }
    vec![Action::Send(Request::RenameSession {
        session: meta.id.clone(),
        name: Some(name.to_string()),
    })]
}

/// The session requests the deferred pass owes the screen — no timers, each
/// fires once per change (see `state::session_list`):
/// - the Sessions level lists its tab's scope when the held rows are another
///   scope's and no request for it went out yet (the `tab` switch);
/// - the Sessions level and the Shift Shift search run the message search
///   for a long enough live query.
///
/// With neither on screen the hits are dropped and an armed delete disarms.
pub(crate) fn wants(state: &mut AppState) -> Vec<Action> {
    let (list_scope, search) = match &state.focus {
        Focus::Overlay(Overlay::Menu { stack, ui })
            if stack.current().is_some_and(|l| l.id == MenuId::Sessions) =>
        {
            let scope = scope(state, ui);
            (Some(scope.clone()), Some((ui.query.clone(), scope)))
        }
        Focus::Overlay(Overlay::Search { search }) => {
            (None, Some((search.query().to_string(), None)))
        }
        _ => (None, None),
    };
    let mut actions = Vec::new();
    match list_scope {
        Some(scope) if state.session_list.requested.as_ref() != Some(&scope) => {
            state.session_list.asked(scope.clone());
            actions.push(Action::Send(list_request(scope, None)));
        }
        Some(_) => {}
        None => state.session_list.confirm_delete = None,
    }
    match search {
        Some((query, cwd)) => {
            if let Some((query, cwd)) = state.session_list.search.want(&query, cwd) {
                actions.push(Action::Send(Request::SearchSessions {
                    query,
                    limit: SEARCH_LIMIT,
                    cwd,
                }));
            }
        }
        None => state.session_list.search.clear(),
    }
    actions
}
