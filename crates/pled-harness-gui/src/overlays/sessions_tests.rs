use std::path::PathBuf;

use pled_harness_types::{ModelRoute, SessionId, SessionMeta};

use super::*;

fn make_entry(
    id: &str,
    name: Option<&str>,
    cwd: &str,
    updated_at_ms: u64,
    status: SessionStatus,
    current: bool,
) -> SessionEntry {
    let mut meta = SessionMeta::new(
        SessionId::new(id),
        PathBuf::from(cwd),
        ModelRoute::new("anthropic", "opus-5.5"),
    );
    meta.name = name.map(str::to_owned);
    meta.updated_at_ms = updated_at_ms;
    SessionEntry::new(meta).status(status).current(current)
}

#[test]
fn session_cost_marks_unpriced_requests_in_switcher_metadata() {
    let entry = make_entry("s1", None, "/work/a", 100, SessionStatus::Idle, true);
    let mut usage = pled_harness_types::UsageTotals {
        cost_usd: Some(1.84),
        unpriced_requests: 1,
        ..Default::default()
    };
    let entry = entry.usage(&usage);
    assert_eq!(entry.cost_label().as_deref(), Some("? + $1.84"));
    usage.cost_usd = None;
    assert_eq!(
        entry.usage(&usage).cost_label().as_deref(),
        Some("unpriced")
    );
}

#[test]
fn groups_sessions_by_project_with_current_project_first_and_newest_within_group() {
    let entries = vec![
        make_entry(
            "s1",
            Some("Older UI"),
            "/work/app",
            100,
            SessionStatus::Idle,
            false,
        ),
        make_entry(
            "s2",
            Some("Other repo"),
            "/work/lib",
            900,
            SessionStatus::Running,
            false,
        ),
        make_entry(
            "s3",
            Some("Active UI"),
            "/work/app",
            500,
            SessionStatus::Idle,
            true,
        ),
        make_entry(
            "s4",
            Some("Waiting lib"),
            "/work/lib",
            300,
            SessionStatus::WaitingForInput,
            false,
        ),
        make_entry(
            "s5",
            Some("Failed tool"),
            "/work/tools",
            50,
            SessionStatus::Failed,
            false,
        ),
    ];

    let groups = group_sessions_by_project(&entries);
    assert_eq!(groups.len(), 3);
    // Current session's project (/work/app) comes first, then /work/lib (max_updated=900), then /work/tools (50).
    assert_eq!(groups[0].cwd, PathBuf::from("/work/app"));
    assert_eq!(groups[0].session_indices, vec![2, 0]);
    assert_eq!(groups[1].cwd, PathBuf::from("/work/lib"));
    assert_eq!(groups[1].session_indices, vec![1, 3]);
    assert_eq!(groups[2].cwd, PathBuf::from("/work/tools"));
    assert_eq!(groups[2].session_indices, vec![4]);
}

#[test]
fn build_session_rows_marks_selectable_indices_skipping_group_headers() {
    let entries = vec![
        make_entry("s1", Some("One"), "/work/a", 200, SessionStatus::Idle, true),
        make_entry(
            "s2",
            Some("Two"),
            "/work/b",
            100,
            SessionStatus::Running,
            false,
        ),
    ];
    let (rows, selectable) = build_session_rows(&entries, "");
    assert_eq!(rows.len(), 4);
    assert!(matches!(rows[0], SessionRowItem::GroupHeader { .. }));
    assert!(matches!(
        rows[1],
        SessionRowItem::Session { entry_index: 0, .. }
    ));
    assert!(matches!(rows[2], SessionRowItem::GroupHeader { .. }));
    assert!(matches!(
        rows[3],
        SessionRowItem::Session { entry_index: 1, .. }
    ));
    assert_eq!(selectable, vec![1, 3]);
}

#[test]
fn fuzzy_search_matches_title_branch_and_last_messages() {
    let mut e1 = make_entry(
        "s1",
        Some("Theme picker"),
        "/work/app",
        200,
        SessionStatus::Idle,
        false,
    );
    e1.meta.git_branch = Some("feat/gui".to_owned());
    let mut e2 = make_entry(
        "s2",
        Some("Daemon sync"),
        "/work/app",
        100,
        SessionStatus::Running,
        false,
    );
    e2.last_messages = vec!["cargo clippy passed".into()];
    let entries = vec![e1, e2];

    let (title_rows, _) = build_session_rows(&entries, "pick");
    assert_eq!(title_rows.len(), 1);
    match &title_rows[0] {
        SessionRowItem::Session {
            entry_index,
            title_highlights,
        } => {
            assert_eq!(*entry_index, 0);
            assert!(!title_highlights.is_empty());
        }
        SessionRowItem::GroupHeader { .. } => panic!("expected session row"),
    }

    let (msg_rows, _) = build_session_rows(&entries, "clippy");
    assert_eq!(msg_rows.len(), 1);
    assert!(matches!(
        msg_rows[0],
        SessionRowItem::Session { entry_index: 1, .. }
    ));

    let (branch_rows, _) = build_session_rows(&entries, "feat/gui");
    assert_eq!(branch_rows.len(), 1);
    assert!(matches!(
        branch_rows[0],
        SessionRowItem::Session { entry_index: 0, .. }
    ));
}

#[test]
fn delete_confirmation_guards_current_session_and_arms_once() {
    let mut armed = None;
    let cur = SessionId::new("s-cur");
    let other = SessionId::new("s-other");

    assert_eq!(
        apply_delete_request(&mut armed, &cur, true, true),
        DeleteAction::RejectedCurrent
    );
    assert_eq!(armed, None);

    assert_eq!(
        apply_delete_request(&mut armed, &other, false, true),
        DeleteAction::Armed
    );
    assert_eq!(armed, Some(other.clone()));

    assert_eq!(
        apply_delete_request(&mut armed, &other, false, true),
        DeleteAction::Confirmed(other.clone())
    );
    assert_eq!(armed, None);

    // Without confirmation requirement, deletes immediately.
    assert_eq!(
        apply_delete_request(&mut armed, &other, false, false),
        DeleteAction::Confirmed(other)
    );
}
