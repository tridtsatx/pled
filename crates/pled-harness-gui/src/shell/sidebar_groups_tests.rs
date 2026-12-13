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

#[test]
fn pinned_projects_come_first_in_pin_order_and_are_flagged() {
    let entries = vec![
        entry("a1", "/a", 40, false),
        entry("b1", "/b", 30, false),
        entry("c1", "/c", 20, false),
    ];
    let groups = sidebar_groups(&entries, &[PathBuf::from("/c"), PathBuf::from("/b")]);
    let order: Vec<(&str, bool)> = groups
        .iter()
        .map(|g| match &g.kind {
            GroupKind::Project { cwd, pinned } => (cwd.to_str().expect("utf8"), *pinned),
            GroupKind::Pinned => ("pinned", false),
        })
        .collect();
    assert_eq!(order, [("/c", true), ("/b", true), ("/a", false)]);
}

#[test]
fn no_pins_is_the_plain_project_grouping() {
    let entries = vec![entry("a1", "/a", 30, false), entry("b1", "/b", 20, false)];
    let groups = sidebar_groups(&entries, &[]);
    assert_eq!(groups.len(), 2);
    assert!(
        groups
            .iter()
            .all(|g| matches!(g.kind, GroupKind::Project { pinned: false, .. }))
    );
}
