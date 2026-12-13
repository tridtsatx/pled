use pled_harness_types::{ModelRoute, SessionMeta};

use super::*;

fn entry(id: &str, cwd: &str, updated: u64) -> SessionEntry {
    let mut meta = SessionMeta::new(SessionId::new(id), cwd.into(), ModelRoute::new("mock", "m"));
    meta.updated_at_ms = updated;
    SessionEntry::new(meta)
}

fn ids(v: &[&str]) -> Vec<SessionId> {
    v.iter().map(|s| SessionId::new(*s)).collect()
}

#[test]
fn sidebar_order_lists_each_project_group_in_turn() {
    let entries = vec![
        entry("a1", "/a", 30),
        entry("b1", "/b", 20),
        entry("a2", "/a", 10),
    ];
    let order = sidebar_order(&entries, &[]);
    let pos = |id: &str| order.iter().position(|s| s.as_str() == id).expect("listed");
    assert_eq!(order.len(), 3);
    assert_eq!(
        (pos("a2") as i64 - pos("a1") as i64).abs(),
        1,
        "one project's rows are adjacent"
    );
}

#[test]
fn slots_are_one_based_and_bounded() {
    let order = ids(&["x", "y"]);
    assert_eq!(slot_session(&order, 1), Some(&SessionId::new("x")));
    assert_eq!(slot_session(&order, 2), Some(&SessionId::new("y")));
    assert_eq!(slot_session(&order, 3), None);
    assert_eq!(slot_session(&order, 0), None);
}

#[test]
fn next_and_previous_wrap_and_a_lone_session_has_no_neighbour() {
    let order = ids(&["x", "y", "z"]);
    let cur = SessionId::new("z");
    assert_eq!(
        step_session(&order, Some(&cur), 1),
        Some(&SessionId::new("x"))
    );
    assert_eq!(
        step_session(&order, Some(&SessionId::new("x")), -1),
        Some(&cur)
    );
    assert_eq!(step_session(&order, None, 1), Some(&SessionId::new("x")));
    assert_eq!(step_session(&order, None, -1), Some(&cur));
    let lone = ids(&["x"]);
    assert_eq!(step_session(&lone, Some(&SessionId::new("x")), 1), None);
    assert_eq!(step_session(&[], None, 1), None);
}
