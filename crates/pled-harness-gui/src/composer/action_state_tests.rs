use std::time::{Duration, Instant};

use super::super::chips::{MAX_QUEUED_STEERS, QueuedSteerList};

use super::{
    CtrlEnterAction, DOUBLE_CTRL_ENTER_WINDOW_MS, FooterAction, UpArrowAction, ctrl_enter_action,
    footer_action, merge_recalled_text, up_arrow_action,
};

#[test]
fn footer_action_idle_empty_is_disabled_send() {
    assert_eq!(
        footer_action(false, false),
        FooterAction::Send { enabled: false }
    );
}

#[test]
fn footer_action_idle_with_text_is_enabled_send() {
    assert_eq!(
        footer_action(false, true),
        FooterAction::Send { enabled: true }
    );
}

#[test]
fn footer_action_busy_empty_is_stop() {
    assert_eq!(footer_action(true, false), FooterAction::Stop);
}

#[test]
fn footer_action_busy_with_text_is_queue() {
    assert_eq!(footer_action(true, true), FooterAction::Queue);
}

#[test]
fn up_recalls_queued_on_blank_draft() {
    assert_eq!(up_arrow_action(true, "", 1), UpArrowAction::RecallQueued);
    assert_eq!(
        up_arrow_action(true, "  \n\t", 3),
        UpArrowAction::RecallQueued
    );
}

#[test]
fn up_passes_through_without_queued_messages() {
    assert_eq!(up_arrow_action(true, "", 0), UpArrowAction::PassThrough);
}

#[test]
fn up_passes_through_when_draft_has_text() {
    assert_eq!(
        up_arrow_action(true, "line one\nline two", 2),
        UpArrowAction::PassThrough
    );
}

#[test]
fn up_passes_through_with_modifiers() {
    assert_eq!(up_arrow_action(false, "", 2), UpArrowAction::PassThrough);
}

#[test]
fn merge_recalled_replaces_blank_draft() {
    assert_eq!(
        merge_recalled_text("fix tests\nthen lint", ""),
        "fix tests\nthen lint"
    );
    assert_eq!(merge_recalled_text("fix tests", "   "), "fix tests");
}

#[test]
fn merge_recalled_prepends_to_existing_draft() {
    assert_eq!(merge_recalled_text("first", "second"), "first\nsecond");
}

#[test]
fn queued_list_pop_last_takes_newest_first() {
    let mut steers = QueuedSteerList::default();
    steers.push("one");
    steers.push("two");
    steers.push("three");
    assert_eq!(steers.pop_last().as_deref(), Some("three"));
    assert_eq!(steers.items(), ["one".to_owned(), "two".to_owned()]);
    assert_eq!(steers.pop_last().as_deref(), Some("two"));
    assert_eq!(steers.pop_last().as_deref(), Some("one"));
    assert_eq!(steers.pop_last(), None);
    assert!(steers.is_empty());
}

#[test]
fn queue_then_unqueue_round_trip_drives_up_decision() {
    let mut steers = QueuedSteerList::default();
    assert_eq!(
        up_arrow_action(true, "", steers.len()),
        UpArrowAction::PassThrough
    );
    steers.push("  steer   me\nplease ");
    assert_eq!(steers.items(), ["steer me please".to_owned()]);
    assert_eq!(
        up_arrow_action(true, "", steers.len()),
        UpArrowAction::RecallQueued
    );
    assert!(steers.pop_last().is_some());
    assert_eq!(
        up_arrow_action(true, "", steers.len()),
        UpArrowAction::PassThrough
    );
}

#[test]
fn queued_list_resync_after_local_pop_is_authoritative() {
    let mut steers = QueuedSteerList::default();
    steers.set_all(["a".to_owned(), "b".to_owned()]);
    let _ = steers.pop_last();
    // Host answered with its real queue (e.g. "b" was already delivered).
    steers.set_all(["a".to_owned()]);
    assert_eq!(steers.items(), ["a".to_owned()]);
}

#[test]
fn queued_list_pop_after_cap_eviction_returns_newest() {
    let mut steers = QueuedSteerList::default();
    for i in 0..=MAX_QUEUED_STEERS {
        steers.push(format!("m{i}"));
    }
    assert_eq!(steers.len(), MAX_QUEUED_STEERS);
    let newest = format!("m{MAX_QUEUED_STEERS}");
    assert_eq!(steers.pop_last(), Some(newest));
}

#[test]
fn ctrl_enter_sends_now_then_interrupts_on_double_press() {
    let now = Instant::now();
    assert_eq!(
        ctrl_enter_action(false, true, 0, None, now),
        CtrlEnterAction::SubmitIdle
    );
    assert_eq!(
        ctrl_enter_action(true, true, 0, None, now),
        CtrlEnterAction::SendNow
    );
    assert_eq!(
        ctrl_enter_action(true, false, 1, None, now),
        CtrlEnterAction::SendQueuedNow
    );
    assert_eq!(
        ctrl_enter_action(true, false, 0, None, now),
        CtrlEnterAction::Ignore
    );
    assert_eq!(
        ctrl_enter_action(
            true,
            false,
            0,
            Some(now),
            now + Duration::from_millis(DOUBLE_CTRL_ENTER_WINDOW_MS)
        ),
        CtrlEnterAction::InterruptAndRunNow
    );
    assert_eq!(
        ctrl_enter_action(
            true,
            true,
            0,
            Some(now),
            now + Duration::from_millis(DOUBLE_CTRL_ENTER_WINDOW_MS + 1)
        ),
        CtrlEnterAction::SendNow
    );
}
