use pled_harness_types::SessionId;

use super::SidebarSelection;

fn id(s: &str) -> SessionId {
    SessionId::new(s)
}

fn order() -> Vec<SessionId> {
    ["a", "b", "c", "d", "e"].map(id).to_vec()
}

#[test]
fn ctrl_click_toggles_one_at_a_time() {
    let (mut sel, order) = (SidebarSelection::default(), order());
    sel.toggle(&id("b"));
    sel.toggle(&id("d"));
    assert_eq!(sel.ids(&order), [id("b"), id("d")]);
    sel.toggle(&id("b"));
    assert_eq!(sel.ids(&order), [id("d")]);
    sel.toggle(&id("d"));
    assert!(sel.is_empty());
}

#[test]
fn shift_click_selects_the_range_from_the_anchor_either_way() {
    let (mut sel, order) = (SidebarSelection::default(), order());
    sel.toggle(&id("b"));
    sel.select_range(&order, &id("d"), None);
    assert_eq!(sel.ids(&order), [id("b"), id("c"), id("d")]);
    // The anchor stays on b: a click above it re-ranges upward, dropping the old range.
    sel.select_range(&order, &id("a"), None);
    assert_eq!(sel.ids(&order), [id("a"), id("b")]);
}

#[test]
fn shift_click_without_an_anchor_starts_from_the_open_session() {
    let (mut sel, order) = (SidebarSelection::default(), order());
    sel.select_range(&order, &id("d"), Some(&id("b")));
    assert_eq!(sel.ids(&order), [id("b"), id("c"), id("d")]);

    let mut lone = SidebarSelection::default();
    lone.select_range(&order, &id("c"), None);
    assert_eq!(lone.ids(&order), [id("c")]);
}

#[test]
fn a_session_that_left_the_list_is_neither_counted_nor_ranged_from() {
    let (mut sel, order) = (SidebarSelection::default(), order());
    sel.toggle(&id("gone"));
    sel.toggle(&id("c"));
    assert_eq!(sel.ids(&order), [id("c")], "gone is not listed");
    // The anchor is c (listed); with an unlisted anchor the click alone is selected.
    let mut stale = SidebarSelection::default();
    stale.toggle(&id("gone"));
    stale.select_range(&order, &id("d"), None);
    assert_eq!(stale.ids(&order), [id("d")]);
}

#[test]
fn clear_forgets_selection_and_anchor() {
    let (mut sel, order) = (SidebarSelection::default(), order());
    sel.toggle(&id("b"));
    sel.clear();
    assert!(sel.is_empty());
    sel.select_range(&order, &id("d"), None);
    assert_eq!(sel.ids(&order), [id("d")], "no leftover anchor");
}
