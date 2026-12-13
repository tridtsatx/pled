use pled_harness_types::Effort;

use super::{pick_changes, settle_pending, shown_effort};

#[test]
fn pending_pick_is_shown_until_the_daemon_confirms_it() {
    // Confirmed Medium, user drags to High: High shows while unconfirmed.
    let pending = Some(Effort::High);
    assert_eq!(settle_pending(Effort::Medium, pending), pending);
    assert_eq!(shown_effort(Effort::Medium, pending), Effort::High);

    // Daemon confirms High: the pending pick is dropped, High still shows.
    assert_eq!(settle_pending(Effort::High, pending), None);
    assert_eq!(shown_effort(Effort::High, None), Effort::High);

    // An older request landing first keeps the newer pick visible.
    let newer = Some(Effort::Max);
    assert_eq!(settle_pending(Effort::High, newer), newer);
    assert_eq!(shown_effort(Effort::High, newer), Effort::Max);
}

#[test]
fn repeated_drag_moves_onto_the_shown_level_send_nothing() {
    assert!(!pick_changes(Effort::Medium, None, Effort::Medium));
    assert!(pick_changes(Effort::Medium, None, Effort::High));
    // Mid-drag, still unconfirmed: hovering the same level again is a no-op...
    assert!(!pick_changes(
        Effort::Medium,
        Some(Effort::High),
        Effort::High
    ));
    // ...but going back to the confirmed level is a real change.
    assert!(pick_changes(
        Effort::Medium,
        Some(Effort::High),
        Effort::Medium
    ));
}
