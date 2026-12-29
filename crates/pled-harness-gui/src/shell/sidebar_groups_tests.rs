use pled_harness_types::{ModelRoute, SessionId, SessionMeta};

use super::*;

fn entry(id: &str, cwd: &str, updated: u64, pinned: bool) -> SessionEntry {
    let mut meta = SessionMeta::new(SessionId::new(id), cwd.into(), ModelRoute::new("mock", "m"));
    meta.updated_at_ms = updated;
    meta.pinned = pinned;
    SessionEntry::new(meta)
}

fn ids(entries: &[SessionEntry], group: &SidebarGroup) -> Vec<String> {
    group
        .rows
        .iter()
        .map(|&ix| entries[ix].meta.id.as_str().to_owned())
        .collect()
}

#[test]
fn pinned_sessions_gather_on_top_across_projects_and_leave_their_project() {
    let entries = vec![
        entry("a1", "/a", 30, false),
        entry("b1", "/b", 20, true),
        entry("a2", "/a", 10, true),
        entry("b2", "/b", 5, false),
    ];
    let groups = sidebar_groups(&entries, &[]);
    assert_eq!(groups[0].kind, GroupKind::Pinned);
    assert_eq!(groups[0].title, "Pinned");
    assert_eq!(ids(&entries, &groups[0]), ["b1", "a2"], "newest first");
    let rest: Vec<String> = groups[1..].iter().flat_map(|g| ids(&entries, g)).collect();
    assert_eq!(rest.len(), 2);
    assert!(rest.contains(&"a1".to_owned()) && rest.contains(&"b2".to_owned()));
}

#[test]
fn a_project_with_only_pinned_sessions_shows_no_header() {
    let entries = vec![entry("a1", "/a", 30, true), entry("b1", "/b", 20, false)];
    let groups = sidebar_groups(&entries, &[]);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].kind, GroupKind::Pinned);
    assert!(
        matches!(&groups[1].kind, GroupKind::Project { cwd, .. } if cwd.as_path() == Path::new("/b"))
    );
}

fn entry_with_status(
    id: &str,
    cwd: &str,
    updated: u64,
    pinned: bool,
    status: SessionStatus,
) -> SessionEntry {
    entry(id, cwd, updated, pinned).status(status)
}

#[test]
fn pinned_projects_come_first_in_pin_order_and_are_flagged() {
    let entries = vec![
        entry("a1", "/a", 40, false),
        entry("b1", "/b", 30, false),
        entry("c1", "/c", 20, false),
    ];
    let groups = sidebar_groups(&entries, &[PathBuf::from("/c"), PathBuf::from("/b")]);
    let order: Vec<(&str, bool, bool)> = groups
        .iter()
        .map(|g| match &g.kind {
            GroupKind::Project {
                cwd,
                pinned,
                active,
            } => (cwd.to_str().expect("utf8"), *pinned, *active),
            GroupKind::Pinned => ("pinned", false, false),
        })
        .collect();
    assert_eq!(
        order,
        [
            ("/c", true, false),
            ("/b", true, false),
            ("/a", false, false)
        ]
    );
}

#[test]
fn no_pins_is_the_plain_project_grouping() {
    let entries = vec![entry("a1", "/a", 30, false), entry("b1", "/b", 20, false)];
    let groups = sidebar_groups(&entries, &[]);
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|g| matches!(
        g.kind,
        GroupKind::Project {
            pinned: false,
            active: false,
            ..
        }
    )));
}

#[test]
fn project_with_active_and_inactive_sessions_splits_with_active_on_top() {
    let entries = vec![
        entry_with_status("boo-run", "/Boo", 10, false, SessionStatus::Running),
        entry("boo-1", "/Boo", 40, false),
        entry("boo-2", "/Boo", 30, false),
        entry("boo-3", "/Boo", 20, false),
        entry("other-pin", "/Other", 50, true),
    ];
    let groups = sidebar_groups(&entries, &[]);
    assert_eq!(groups.len(), 3);
    assert_eq!(
        groups[0].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/Boo"),
            pinned: false,
            active: true,
        }
    );
    assert_eq!(groups[0].title, "Boo");
    assert_eq!(ids(&entries, &groups[0]), ["boo-run"]);
    assert_eq!(groups[1].kind, GroupKind::Pinned);
    assert_eq!(ids(&entries, &groups[1]), ["other-pin"]);
    assert_eq!(
        groups[2].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/Boo"),
            pinned: false,
            active: false,
        }
    );
    assert_eq!(groups[2].title, "Boo");
    assert_eq!(ids(&entries, &groups[2]), ["boo-1", "boo-2", "boo-3"]);
}

#[test]
fn project_with_only_active_sessions_shows_single_active_group() {
    let entries = vec![
        entry_with_status("a1", "/a", 10, false, SessionStatus::Running),
        entry("b1", "/b", 20, false),
    ];
    let groups = sidebar_groups(&entries, &[]);
    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups[0].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/a"),
            pinned: false,
            active: true,
        }
    );
    assert_eq!(
        groups[1].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/b"),
            pinned: false,
            active: false,
        }
    );
}

#[test]
fn active_pinned_session_moves_to_active_project_without_duplicate_in_pinned() {
    let entries = vec![
        entry_with_status("p-run", "/a", 10, true, SessionStatus::Running),
        entry("b1", "/b", 20, false),
    ];
    let groups = sidebar_groups(&entries, &[PathBuf::from("/a")]);
    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups[0].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/a"),
            pinned: true,
            active: true,
        }
    );
    assert_eq!(ids(&entries, &groups[0]), ["p-run"]);
    assert_eq!(
        groups[1].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/b"),
            pinned: false,
            active: false,
        }
    );
}

#[test]
fn waiting_for_input_sorts_before_running_within_and_across_active_groups() {
    let entries = vec![
        entry_with_status("a-run", "/a", 100, false, SessionStatus::Running),
        entry_with_status("b-run", "/b", 50, false, SessionStatus::Running),
        entry_with_status("b-wait", "/b", 10, false, SessionStatus::WaitingForInput),
        entry("c-fail", "/c", 200, false).status(SessionStatus::Failed),
    ];
    let groups = sidebar_groups(&entries, &[]);
    assert_eq!(groups.len(), 3);
    assert_eq!(
        groups[0].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/b"),
            pinned: false,
            active: true,
        }
    );
    assert_eq!(ids(&entries, &groups[0]), ["b-wait", "b-run"]);
    assert_eq!(
        groups[1].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/a"),
            pinned: false,
            active: true,
        }
    );
    assert_eq!(ids(&entries, &groups[1]), ["a-run"]);
    assert_eq!(
        groups[2].kind,
        GroupKind::Project {
            cwd: PathBuf::from("/c"),
            pinned: false,
            active: false,
        }
    );
    assert_eq!(ids(&entries, &groups[2]), ["c-fail"]);
}

#[test]
fn sidebar_order_lists_active_sessions_first_with_unique_ids() {
    let entries = vec![
        entry("boo-idle", "/Boo", 50, false),
        entry_with_status("boo-run", "/Boo", 10, false, SessionStatus::Running),
        entry("pin-idle", "/Other", 40, true),
        entry_with_status(
            "pin-wait",
            "/Other",
            5,
            true,
            SessionStatus::WaitingForInput,
        ),
    ];
    let order = crate::shell::session_nav::sidebar_order(&entries, &[]);
    let got: Vec<&str> = order.iter().map(SessionId::as_str).collect();
    assert_eq!(got, ["pin-wait", "boo-run", "pin-idle", "boo-idle"]);
    let unique: std::collections::HashSet<&str> = got.iter().copied().collect();
    assert_eq!(unique.len(), got.len());
}
