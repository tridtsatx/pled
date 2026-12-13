//! The Sessions level's management: tabs and their want, paging, rename,
//! the two-step delete, and the message search in the level and in the
//! Shift Shift search.

use std::path::PathBuf;

use pled_harness_types::{Reply, SessionSearchHit};

use super::*;

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn ids(view: &MenuView) -> Vec<&str> {
    view.rows
        .iter()
        .filter_map(|r| r.id().map(RowId::as_str))
        .collect()
}

fn elsewhere(id: &str) -> SessionMeta {
    let mut s = session(id, now_ms());
    s.cwd = PathBuf::from("/work/other");
    s
}

/// The level open in `state.focus`, as the event loop holds it.
fn open_level(state: &mut AppState) {
    state.focus = Focus::Overlay(Overlay::Menu {
        stack: MenuStack::root(MenuId::Sessions),
        ui: MenuUiState::default(),
    });
}

fn level_ui(state: &mut AppState) -> &mut MenuUiState {
    match &mut state.focus {
        Focus::Overlay(Overlay::Menu { ui, .. }) => ui,
        other => panic!("menu expected, got {other:?}"),
    }
}

/// One key through the open level, the way `keys::handle_key` routes it.
fn press(state: &mut AppState, key: KeyEvent) -> Vec<Action> {
    let Focus::Overlay(Overlay::Menu { mut stack, mut ui }) =
        std::mem::replace(&mut state.focus, Focus::Normal)
    else {
        panic!("menu expected");
    };
    let actions = handle_menu_key(state, &mut stack, &mut ui, key);
    if !stack.is_empty() {
        state.focus = Focus::Overlay(Overlay::Menu { stack, ui });
    }
    actions
}

#[test]
fn tabs_scope_the_rows_and_the_switch_asks_for_the_other_list() {
    let mut state = make_state(vec![session("here", now_ms()), elsewhere("there")]);
    // The level's project page landed; the shared list keeps every project.
    state.session_list.asked(Some(PathBuf::from(PROJECT)));
    state.session_list.apply_page(
        vec![session("here", now_ms())],
        Some(PathBuf::from(PROJECT)),
        None,
        None,
    );
    open_level(&mut state);
    assert!(
        wants(&mut state).is_empty(),
        "this scope is already asked for"
    );

    let project = view(&state, &MenuUiState::default());
    assert_eq!(ids(&project), ["here"]);
    let tabs = project.tabs.expect("two tabs");
    assert_eq!((tabs.items[0].count, tabs.items[1].count), (1, 2));

    press(&mut state, key(KeyCode::Tab));
    assert_eq!(level_ui(&mut state).tab, TAB_ALL);
    let all = MenuUiState {
        tab: TAB_ALL,
        ..MenuUiState::default()
    };
    assert_eq!(ids(&view(&state, &all)), ["here", "there"]);
    assert_eq!(
        wants(&mut state),
        [Action::Send(Request::ListSessions {
            limit: LIST_LIMIT,
            cwd: None,
            before: None,
        })]
    );
    assert!(wants(&mut state).is_empty(), "once per scope");
}

#[test]
fn the_paging_row_asks_for_the_page_after_the_held_ones() {
    let mut state = make_state(vec![session("a", now_ms())]);
    let next = SessionCursor {
        updated_at_ms: 5,
        id: SessionId::new("a"),
    };
    state.session_list.asked(Some(PathBuf::from(PROJECT)));
    state.session_list.apply_page(
        vec![session("a", now_ms())],
        Some(PathBuf::from(PROJECT)),
        None,
        Some(next.clone()),
    );
    let v = view(&state, &MenuUiState::default());
    assert_eq!(ids(&v).last(), Some(&MORE_ROW));

    let mut stack = MenuStack::root(MenuId::Sessions);
    let mut ui = MenuUiState::default();
    let actions = on_row(&mut state, &mut stack, &mut ui, &RowId::new(MORE_ROW));
    assert_eq!(
        actions,
        [Action::Send(Request::ListSessions {
            limit: LIST_LIMIT,
            cwd: Some(PathBuf::from(PROJECT)),
            before: Some(next),
        })]
    );
    assert!(!stack.is_empty(), "paging keeps the menu open");

    // The held list is all projects: the project tab does not page it.
    state.session_list.scope = None;
    assert!(!ids(&view(&state, &MenuUiState::default())).contains(&MORE_ROW));
}

/// A runtime: the delete reply rewrites the list's cache file off-thread.
#[tokio::test]
async fn delete_takes_two_presses_on_the_same_session_and_never_the_current_one() {
    let mut state = make_state(vec![session("old", now_ms()), session("live", now_ms())]);
    let cache_dir = tempfile::tempdir().unwrap();
    state.cache = crate::cache::DiskCache::new(cache_dir.path().to_path_buf());
    state.meta = Some(session("live", now_ms()));
    open_level(&mut state);
    level_ui(&mut state).cursor = RowId::new("old");

    assert!(press(&mut state, ctrl('x')).is_empty());
    let ui = level_ui(&mut state).clone();
    let warn = view(&state, &ui).status.expect("the armed warning");
    assert_eq!(warn.kind, StatusKind::Warn);
    assert!(warn.text.contains("ctrl+x again deletes"), "{}", warn.text);
    assert_eq!(
        press(&mut state, ctrl('x')),
        [Action::Send(Request::DeleteSession {
            session: SessionId::new("old"),
        })]
    );

    // The attached session offers no delete at all.
    level_ui(&mut state).cursor = RowId::new("live");
    assert!(press(&mut state, ctrl('x')).is_empty());
    assert!(press(&mut state, ctrl('x')).is_empty());

    // The reply drops the row everywhere it shows.
    crate::app::handle_reply(
        Ok(Reply::SessionDeleted {
            session: SessionId::new("old"),
        }),
        &mut state,
        None,
    );
    assert!(state.sessions.iter().all(|s| s.id.as_str() != "old"));
}

#[test]
fn rename_edits_in_place_and_sends_the_trimmed_name() {
    let mut s = session("s1", now_ms());
    s.first_prompt = Some("fix it".into());
    let mut state = make_state(vec![s]);
    open_level(&mut state);

    press(&mut state, ctrl('r'));
    let ui = level_ui(&mut state).clone();
    assert!(matches!(&ui.mode, MenuMode::Edit { buffer, .. } if buffer == "fix it"));
    assert!(
        view(&state, &ui)
            .rows
            .iter()
            .any(|r| matches!(r, MenuRow::Value { id, .. } if id.as_str() == "s1")),
        "the edited row draws as a value"
    );
    // Enter on the untouched derived title sends nothing.
    assert!(press(&mut state, key(KeyCode::Enter)).is_empty());

    press(&mut state, ctrl('r'));
    for _ in 0.."fix it".len() {
        press(&mut state, key(KeyCode::Backspace));
    }
    for c in " socket race ".chars() {
        press(&mut state, key(KeyCode::Char(c)));
    }
    assert_eq!(
        press(&mut state, key(KeyCode::Enter)),
        [Action::Send(Request::RenameSession {
            session: SessionId::new("s1"),
            name: Some("socket race".into()),
        })]
    );
}

#[test]
fn message_hits_list_under_their_own_section_and_resume() {
    let mut state = make_state(vec![session("titled", now_ms())]);
    state.session_list.asked(Some(PathBuf::from(PROJECT)));
    open_level(&mut state);
    for c in "sock".chars() {
        press(&mut state, key(KeyCode::Char(c)));
    }
    assert_eq!(
        wants(&mut state),
        [Action::Send(Request::SearchSessions {
            query: "sock".into(),
            limit: 20,
            cwd: Some(PathBuf::from(PROJECT)),
        })]
    );
    crate::app::handle_reply(
        Ok(Reply::SessionSearch {
            query: "sock".into(),
            cwd: Some(PathBuf::from(PROJECT)),
            hits: vec![SessionSearchHit {
                meta: session("deep", now_ms()),
                snippet: "the \u{1}socket\u{2} race".into(),
            }],
            failed: None,
        }),
        &mut state,
        None,
    );
    let Focus::Overlay(Overlay::Menu { stack, ui }) = &state.focus else {
        panic!("menu expected");
    };
    let v = crate::ui::menu::view_for(stack, &state, ui);
    assert!(section_labels(&v).contains(&"in messages".to_string()));
    assert_eq!(ids(&v), ["fts:deep"]);

    let mut stack = MenuStack::root(MenuId::Sessions);
    let mut ui = MenuUiState::default();
    let actions = on_row(&mut state, &mut stack, &mut ui, &RowId::new("fts:deep"));
    assert!(matches!(
        actions.as_slice(),
        [Action::SwitchSession { attach: Attach::Resume { session } }] if session.as_str() == "deep"
    ));

    // Leaving the level drops the hits.
    state.focus = Focus::Normal;
    wants(&mut state);
    assert!(state.session_list.search.hits.is_empty());
}

#[test]
fn the_shift_shift_search_shows_message_hits_when_they_land() {
    // Listed too, under a title the query also matches: still one row.
    let mut listed = session("deep", now_ms());
    listed.name = Some("socket work".into());
    let mut state = make_state(vec![listed]);
    crate::keys_search::open(&mut state);
    for c in "socket".chars() {
        crate::keys_search::handle_key(&mut state, key(KeyCode::Char(c)));
    }
    assert_eq!(
        wants(&mut state),
        [Action::Send(Request::SearchSessions {
            query: "socket".into(),
            limit: 20,
            cwd: None,
        })]
    );
    crate::app::handle_reply(
        Ok(Reply::SessionSearch {
            query: "socket".into(),
            cwd: None,
            hits: vec![SessionSearchHit {
                meta: session("deep", now_ms()),
                snippet: "we fixed the \u{1}socket\u{2} race".into(),
            }],
            failed: None,
        }),
        &mut state,
        None,
    );
    let Focus::Overlay(Overlay::Search { search }) = &state.focus else {
        panic!("search expected");
    };
    let hits: Vec<_> = search
        .visible()
        .filter(|h| h.target == crate::ui::search::Target::Session("deep".into()))
        .collect();
    assert_eq!(hits.len(), 1, "one row per session");
    assert_eq!(hits[0].label, "we fixed the socket race");
}

/// The level's project page is its own: the shared all-projects list the
/// Shift Shift source and the cache read stays as the attach refresh left it.
#[test]
fn a_project_page_never_narrows_the_shared_list() {
    let mut state = make_state(vec![session("here", now_ms()), elsewhere("there")]);
    let actions = open(&mut state, MenuId::Sessions);
    assert_eq!(actions.len(), 1);
    crate::app::handle_reply(
        Ok(Reply::Sessions {
            sessions: vec![session("here", now_ms())],
            cwd: Some(PathBuf::from(PROJECT)),
            before: None,
            next: None,
        }),
        &mut state,
        None,
    );
    assert_eq!(state.sessions.len(), 2);
    assert_eq!(state.session_list.rows.len(), 1);
}

/// Arming the delete retires a parked status, so the warning shows.
#[test]
fn the_delete_warning_replaces_a_parked_status() {
    let mut state = make_state(vec![session("old", now_ms())]);
    open_level(&mut state);
    level_ui(&mut state).status = Some(StatusLine::error("a parked rename error"));
    press(&mut state, ctrl('x'));
    let ui = level_ui(&mut state).clone();
    let status = view(&state, &ui).status.expect("a status");
    assert_eq!(status.kind, StatusKind::Warn);
}
