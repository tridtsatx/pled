use super::*;
use crate::transcript::model::{TimelineEntry, TimelineEntryKind, TimelineKey};

fn thinking(cell_id: u64, complete: bool) -> TimelineEntry {
    TimelineEntry {
        key: TimelineKey::Thinking(cell_id),
        version: 0,
        kind: TimelineEntryKind::Thinking {
            cell_id,
            text: "hmm".to_owned(),
            complete,
            duration_label: None,
            wait_label: None,
            ts_ms: 0,
        },
    }
}

fn working() -> TimelineEntry {
    TimelineEntry {
        key: TimelineKey::Working,
        version: 0,
        kind: TimelineEntryKind::Working {
            label: "Thinking…".to_owned(),
            started_at: None,
            awaiting_approval: false,
            tokens: 0,
            effort: None,
        },
    }
}

fn turn_end(cell_id: u64) -> TimelineEntry {
    TimelineEntry {
        key: TimelineKey::TurnEnd(cell_id),
        version: 0,
        kind: TimelineEntryKind::TurnEnd {
            cell_id,
            stats: pled_harness_app::state::stats::CellStats::Stopped(0),
        },
    }
}

#[test]
fn streaming_thought_opens_as_preview_and_closes_when_done() {
    let mut exp = ThinkingExpansion::default();
    assert_eq!(exp.follow_streaming(Some(7)), [None, Some(7)]);
    assert!(exp.is_open(7));
    assert!(exp.is_preview(7));
    // Same thought on the next event: nothing to re-measure.
    assert_eq!(exp.follow_streaming(Some(7)), [None, None]);

    assert_eq!(exp.follow_streaming(None), [Some(7), None]);
    assert!(!exp.is_open(7));
    assert!(!exp.is_preview(7));
}

#[test]
fn next_thought_takes_over_the_preview() {
    let mut exp = ThinkingExpansion::default();
    exp.follow_streaming(Some(1));
    assert_eq!(exp.follow_streaming(Some(2)), [Some(1), Some(2)]);
    assert!(!exp.is_open(1));
    assert!(exp.is_preview(2));
}

#[test]
fn user_collapse_while_streaming_sticks_through_completion() {
    let mut exp = ThinkingExpansion::default();
    exp.follow_streaming(Some(3));
    exp.toggle(3);
    assert!(!exp.is_open(3));
    exp.follow_streaming(Some(3));
    assert!(
        !exp.is_open(3),
        "auto logic must not reopen a user-closed block"
    );
    exp.follow_streaming(None);
    assert!(!exp.is_open(3));
}

#[test]
fn user_expand_survives_completion_and_is_not_a_preview() {
    let mut exp = ThinkingExpansion::default();
    exp.follow_streaming(Some(4));
    exp.toggle(4); // close
    exp.toggle(4); // reopen by hand
    assert!(exp.is_open(4));
    assert!(!exp.is_preview(4), "a user-opened block shows in full");
    exp.follow_streaming(None);
    assert!(exp.is_open(4), "completion must keep the user's choice");
}

#[test]
fn completed_blocks_toggle_by_hand() {
    let mut exp = ThinkingExpansion::default();
    exp.toggle(9);
    assert!(exp.is_open(9));
    assert!(!exp.is_preview(9));
    exp.toggle(9);
    assert!(!exp.is_open(9));
}

#[test]
fn remove_and_clear_forget_blocks() {
    let mut exp = ThinkingExpansion::default();
    exp.follow_streaming(Some(5));
    exp.toggle(6);
    exp.remove(5);
    assert!(!exp.is_open(5));
    // The evicted block is no longer tracked: the next stream end has nothing to close.
    assert_eq!(exp.follow_streaming(None), [None, None]);
    exp.clear();
    assert!(!exp.is_open(6));
}

#[test]
fn streaming_thought_needs_a_live_turn_and_the_newest_row() {
    let rows = vec![thinking(1, true), thinking(2, false), working()];
    assert_eq!(streaming_thought(&rows, true), Some(2));
    // Cancelled turn: an unfinished thought is not live.
    assert_eq!(streaming_thought(&rows, false), None);
    // A finished thought is not streaming.
    assert_eq!(
        streaming_thought(&[thinking(1, true), working()], true),
        None
    );
    // Something came after the thought: it is over, whatever its flag says.
    assert_eq!(
        streaming_thought(&[thinking(2, false), turn_end(3), working()], true),
        None
    );
}

#[test]
fn instant_of_unknown_timestamp_is_none() {
    assert!(instant_of(0, 10_000).is_none());
    let started = instant_of(4_000, 10_000).map(|i| i.elapsed());
    assert!(started.is_some_and(|d| d >= Duration::from_secs(6)));
}

#[test]
fn streaming_tracks_the_followed_thought() {
    let mut state = ThinkingExpansion::default();
    assert_eq!(state.streaming(), None);
    state.follow_streaming(Some(7));
    assert_eq!(state.streaming(), Some(7));
    state.follow_streaming(None);
    assert_eq!(state.streaming(), None);
}

#[test]
fn without_auto_open_the_streaming_thought_stays_closed_but_tracked() {
    let mut exp = ThinkingExpansion::default();
    exp.auto_open_enabled(false);
    exp.follow_streaming(Some(9));
    assert_eq!(exp.streaming(), Some(9));
    assert!(!exp.is_open(9));
    exp.toggle(9);
    assert!(exp.is_open(9));
    assert!(!exp.is_preview(9), "a hand-opened block is shown in full");
}

fn answer(cell_id: u64, complete: bool) -> TimelineEntry {
    TimelineEntry {
        key: TimelineKey::Assistant(cell_id),
        version: 0,
        kind: TimelineEntryKind::Assistant {
            cell_id,
            text: "ok".to_owned(),
            complete,
            ts_ms: 0,
        },
    }
}

#[test]
fn streaming_answer_is_only_the_newest_unfinished_text_of_a_live_turn() {
    assert_eq!(
        streaming_answer(&[answer(1, false), working()], true),
        Some(1)
    );
    // Cancelled turn: no caret.
    assert_eq!(streaming_answer(&[answer(1, false)], false), None);
    assert_eq!(streaming_answer(&[answer(1, true)], true), None);
    // A thought or a tool call follows the text: the text is done even though the
    // model's response is not, so its caret must not hang above the next row.
    assert_eq!(
        streaming_answer(&[answer(1, false), thinking(2, false)], true),
        None
    );
    assert_eq!(
        streaming_answer(&[answer(1, false), turn_end(2)], true),
        None
    );
}

fn user(cell_id: u64) -> TimelineEntry {
    TimelineEntry {
        key: TimelineKey::User(cell_id),
        version: 0,
        kind: TimelineEntryKind::User {
            cell_id,
            turn_number: 1,
            text: "send now".to_owned(),
            ts_ms: 0,
            images: Vec::new(),
            files: Vec::new(),
        },
    }
}

fn background_result(cell_id: u64) -> TimelineEntry {
    TimelineEntry {
        key: TimelineKey::BackgroundResult(cell_id),
        version: 0,
        kind: TimelineEntryKind::BackgroundResult {
            cell_id,
            result: pled_harness_app::state::BackgroundResult {
                kind: pled_harness_app::state::BackgroundKind::Task,
                label: "ssh mikrotik".to_owned(),
                outcome: pled_harness_app::state::BackgroundOutcome::Completed,
                exit_code: Some(0),
                duration_ms: 61_000,
            },
        },
    }
}

fn notice(cell_id: u64) -> TimelineEntry {
    TimelineEntry {
        key: TimelineKey::Notice(cell_id),
        version: 0,
        kind: TimelineEntryKind::Notice {
            cell_id,
            level: pled_harness_types::ToastLevel::Info,
            text: "info".to_owned(),
        },
    }
}

fn warn_block(cell_id: u64) -> TimelineEntry {
    TimelineEntry {
        key: TimelineKey::WarnBlock(cell_id),
        version: 0,
        kind: TimelineEntryKind::WarnBlock {
            cell_id,
            text: "warn".to_owned(),
        },
    }
}

#[test]
fn send_now_user_message_supersedes_unfinished_thinking() {
    let mut exp = ThinkingExpansion::default();
    let before = vec![thinking(1, false), working()];
    assert_eq!(streaming_thought(&before, true), Some(1));
    exp.follow_streaming(Some(1));
    assert!(exp.is_streaming(1));

    let after = vec![thinking(1, false), user(2), working()];
    assert_eq!(streaming_thought(&after, true), None);
    assert_eq!(exp.follow_streaming(None), [Some(1), None]);
    assert!(!exp.is_streaming(1));
    assert_eq!(exp.streaming(), None);
}

#[test]
fn background_result_and_notices_keep_streaming_thought_and_answer_active() {
    assert_eq!(
        streaming_thought(&[thinking(1, false), background_result(2), working()], true),
        Some(1)
    );
    assert_eq!(
        streaming_thought(
            &[thinking(1, false), notice(2), warn_block(3), working()],
            true,
        ),
        Some(1)
    );
    assert_eq!(
        streaming_answer(&[answer(1, false), background_result(2), working()], true),
        Some(1)
    );
}
