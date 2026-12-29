use pled_harness_types::{ModelRoute, SessionId, SessionMeta};

use super::*;

fn entry(id: &str, prompt: Option<&str>, name: Option<&str>) -> SessionEntry {
    let mut meta = SessionMeta::new(
        SessionId::new(id),
        "/w".into(),
        ModelRoute::new("mock", "m"),
    );
    meta.first_prompt = prompt.map(str::to_owned);
    meta.name = name.map(str::to_owned);
    SessionEntry::new(meta)
}

#[test]
fn only_untouched_idle_sessions_are_empty() {
    let entries = vec![
        entry("a", None, None),
        entry("b", Some("hello"), None),
        entry("c", None, Some("named")),
        entry("d", None, None).current(true),
        entry("e", None, None).status(SessionStatus::Running),
    ];
    let ids: Vec<String> = empty_session_ids(&entries)
        .iter()
        .map(|id| id.as_str().to_owned())
        .collect();
    assert_eq!(ids, ["a"]);
}

fn enabled(items: &[MenuItemSpec<SessionMenuAction>], action: SessionMenuAction) -> bool {
    items
        .iter()
        .find(|i| i.action == action)
        .is_some_and(|i| i.enabled)
}

fn labels(items: &[MenuItemSpec<SessionMenuAction>]) -> Vec<String> {
    items.iter().map(|i| i.label.to_string()).collect()
}

#[test]
fn busy_sessions_cannot_be_archived_or_deleted() {
    let idle = menu_items(&MenuTarget::session(&entry("a", Some("x"), None)), 0, true);
    assert!(enabled(&idle, SessionMenuAction::Delete));
    assert!(enabled(&idle, SessionMenuAction::Archive));
    assert!(
        !enabled(&idle, SessionMenuAction::DeleteEmpty),
        "nothing empty to delete"
    );

    let open = entry("a", Some("x"), None).current(true);
    let current = menu_items(&MenuTarget::session(&open), 3, true);
    assert!(!enabled(&current, SessionMenuAction::Delete));
    assert!(!enabled(&current, SessionMenuAction::Archive));
    assert!(enabled(&current, SessionMenuAction::Rename));
    assert!(enabled(&current, SessionMenuAction::Clone));
    assert!(enabled(&current, SessionMenuAction::DeleteEmpty));
}

#[test]
fn clone_is_available_on_idle_and_busy_sessions() {
    let idle = menu_items(&MenuTarget::session(&entry("a", Some("x"), None)), 0, true);
    assert!(enabled(&idle, SessionMenuAction::Clone));
    assert!(labels(&idle).iter().any(|label| label == "Clone"));

    let running = entry("b", Some("x"), None).status(SessionStatus::Running);
    let busy = menu_items(&MenuTarget::session(&running), 0, false);
    assert!(enabled(&busy, SessionMenuAction::Clone));
}

#[test]
fn the_pin_row_follows_the_stored_flag() {
    let mut pinned = entry("a", Some("x"), None);
    pinned.meta.pinned = true;
    let items = menu_items(&MenuTarget::session(&pinned), 0, true);
    assert!(enabled(&items, SessionMenuAction::Unpin));
    assert!(!items.iter().any(|i| i.action == SessionMenuAction::Pin));
    let items = menu_items(&MenuTarget::session(&entry("b", Some("x"), None)), 0, true);
    assert!(enabled(&items, SessionMenuAction::Pin));
}

#[test]
fn a_selection_menu_counts_what_it_acts_on_and_leaves_busy_sessions_out() {
    let a = entry("a", Some("x"), None);
    let b = entry("b", Some("x"), None);
    let open = entry("c", Some("x"), None).current(true);
    let target = MenuTarget::selection(&[&a, &b, &open]);
    let items = menu_items(&target, 0, true);
    assert_eq!(
        labels(&items),
        [
            "Archive 2",
            "Spoiler 3",
            "Delete 2…",
            "Delete empty sessions"
        ]
    );
    assert!(enabled(&items, SessionMenuAction::Archive));
    assert!(enabled(&items, SessionMenuAction::Spoiler));
    assert!(!enabled(&items, SessionMenuAction::DeleteEmpty));
    let MenuTarget::Selection { ids, all_ids, .. } = target else {
        panic!("several sessions make a selection target");
    };
    assert_eq!(ids, [SessionId::new("a"), SessionId::new("b")]);
    assert_eq!(
        all_ids,
        [
            SessionId::new("a"),
            SessionId::new("b"),
            SessionId::new("c")
        ]
    );

    let only_busy = menu_items(&MenuTarget::selection(&[&open, &open]), 0, true);
    assert!(!enabled(&only_busy, SessionMenuAction::Archive));
    assert!(!enabled(&only_busy, SessionMenuAction::Delete));
    assert!(enabled(&only_busy, SessionMenuAction::Spoiler));
}

#[test]
fn a_lone_selected_session_gets_the_plain_session_menu() {
    let a = entry("a", Some("x"), None);
    assert!(matches!(
        MenuTarget::selection(&[&a]),
        MenuTarget::Session { .. }
    ));
}

#[test]
fn a_project_menu_pins_or_unpins_it() {
    let project = |pinned| MenuTarget::Project {
        cwd: "/w".into(),
        pinned,
    };
    assert_eq!(
        labels(&menu_items(&project(false), 0, true)),
        ["Pin project", "Open folder"]
    );
    assert_eq!(
        labels(&menu_items(&project(true), 0, true)),
        ["Unpin project", "Open folder"]
    );
}

#[test]
fn a_remote_window_has_no_open_folder() {
    let session = MenuTarget::session(&entry("a", Some("x"), None));
    let local = labels(&menu_items(&session, 0, true));
    let remote = labels(&menu_items(&session, 0, false));
    assert!(local.iter().any(|label| label == "Open folder"));
    assert!(!remote.iter().any(|label| label == "Open folder"));
    assert_eq!(remote.len() + 1, local.len());
}

#[test]
fn spoiler_rows_follow_session_and_global_summaries() {
    let plain = entry("a", Some("secret"), None);
    let hidden = entry("b", Some("secret"), None).spoilered(true);

    let none_hidden = menu_items_with_options(
        &MenuTarget::session(&plain),
        0,
        SpoilerSummary::from_entries(std::slice::from_ref(&plain), false),
        true,
        true,
    );
    assert!(enabled(&none_hidden, SessionMenuAction::Spoiler));
    assert!(enabled(&none_hidden, SessionMenuAction::SpoilerAll));
    assert!(
        !none_hidden
            .iter()
            .any(|i| i.action == SessionMenuAction::Reveal)
    );
    assert!(
        !none_hidden
            .iter()
            .any(|i| i.action == SessionMenuAction::RevealAll)
    );

    let all_hidden = menu_items_with_options(
        &MenuTarget::session(&hidden),
        0,
        SpoilerSummary::from_entries(std::slice::from_ref(&hidden), true),
        true,
        true,
    );
    assert!(enabled(&all_hidden, SessionMenuAction::Reveal));
    assert!(enabled(&all_hidden, SessionMenuAction::RevealAll));
    assert!(
        !all_hidden
            .iter()
            .any(|i| i.action == SessionMenuAction::Spoiler)
    );
    assert!(
        !all_hidden
            .iter()
            .any(|i| i.action == SessionMenuAction::SpoilerAll)
    );

    let mixed_summary = SpoilerSummary::from_entries(&[plain.clone(), hidden.clone()], false);
    assert!(mixed_summary.any_spoilered);
    assert!(!mixed_summary.all_spoilered);
    let mixed = menu_items_with_options(&MenuTarget::session(&plain), 0, mixed_summary, true, true);
    assert!(enabled(&mixed, SessionMenuAction::Spoiler));
    assert!(enabled(&mixed, SessionMenuAction::SpoilerAll));
    assert!(enabled(&mixed, SessionMenuAction::RevealAll));

    let mixed_sel = menu_items(&MenuTarget::selection(&[&plain, &hidden]), 0, true);
    assert_eq!(
        labels(&mixed_sel),
        [
            "Archive 2",
            "Spoiler 2",
            "Reveal 2",
            "Delete 2…",
            "Delete empty sessions"
        ]
    );
    let all_sel = menu_items(&MenuTarget::selection(&[&hidden, &hidden]), 0, true);
    assert_eq!(
        labels(&all_sel),
        [
            "Archive 2",
            "Reveal 2",
            "Delete 2…",
            "Delete empty sessions"
        ]
    );
}

#[test]
fn delete_prompt_masks_spoilered_session_title() {
    let secret = entry("s", Some("Top secret chat"), None).spoilered(true);
    let (_, question) = delete_prompt(&MenuTarget::session(&secret)).expect("prompt");
    assert!(!question.contains("Top secret chat"));
    assert!(question.contains("Hidden session"));
}
