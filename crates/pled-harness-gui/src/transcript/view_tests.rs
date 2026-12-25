use std::collections::HashSet;

use pled_harness_types::transcript::ToolStatus;
use pled_harness_types::{CallId, TranscriptKind};

use super::super::model::{TimelineEntry, TimelineEntryKind, TimelineKey};
use super::super::tools::ToolCallRow;
use super::take_finished;

fn tool(cell_id: u64, status: ToolStatus) -> TimelineEntry {
    let item = TranscriptKind::ToolCall {
        call_id: CallId::new(format!("call_{cell_id}")),
        name: "webfetch".to_owned(),
        title: "webfetch".to_owned(),
        intent: None,
        status,
        preview: String::new(),
        diff: None,
        duration_ms: None,
        task: None,
    };
    let row = ToolCallRow::from_transcript(&item).expect("tool row");
    TimelineEntry::new(
        TimelineKey::Tool(cell_id),
        0,
        TimelineEntryKind::Tool {
            cell_id,
            call_id: Some(CallId::new(format!("call_{cell_id}"))),
            row: Box::new(row),
        },
    )
}

/// A row opened mid-call has no record to fetch yet; its details are asked for once, when
/// the call stops running.
#[test]
fn details_of_a_row_opened_mid_call_are_fetched_once_it_finishes() {
    let mut pending = HashSet::from([1, 2]);

    let running = [tool(1, ToolStatus::Running), tool(2, ToolStatus::Running)];
    assert!(take_finished(&mut pending, &running).is_empty());

    let one_done = [tool(1, ToolStatus::Ok), tool(2, ToolStatus::Running)];
    assert_eq!(
        take_finished(&mut pending, &one_done),
        [CallId::new("call_1")]
    );
    assert_eq!(pending, HashSet::from([2]));
    assert!(
        take_finished(&mut pending, &one_done).is_empty(),
        "asked once"
    );
}

fn user_entry(id: u64) -> TimelineEntry {
    TimelineEntry::new(
        TimelineKey::User(id),
        0,
        TimelineEntryKind::User {
            cell_id: id,
            turn_number: id as usize,
            text: format!("u{id}"),
            ts_ms: id,
            images: Vec::new(),
            files: Vec::new(),
        },
    )
}

fn banner_entry(loading: bool) -> TimelineEntry {
    TimelineEntry::new(
        TimelineKey::HistoryBanner,
        u64::from(loading),
        TimelineEntryKind::HistoryBanner { loading },
    )
}

#[test]
fn history_banner_prepend_restores_anchor_to_previous_first_item() {
    use super::super::diff::{ScrollAnchorKey, capture_anchor, resolve_anchor};

    let old = vec![banner_entry(false), user_entry(10), user_entry(11)];
    let anchor = capture_anchor(&old, 0);
    assert_eq!(
        anchor,
        Some(ScrollAnchorKey::AfterBanner(TimelineKey::User(10)))
    );
    let anchor = anchor.expect("captured");

    // Banner stays and 2 older items are prepended: old[1] shifts from 1 -> 3.
    let with_banner = vec![
        banner_entry(false),
        user_entry(8),
        user_entry(9),
        user_entry(10),
        user_entry(11),
    ];
    assert_eq!(resolve_anchor(&anchor, &with_banner), Some(3));

    // Banner removed and 1 older item prepended: old[1] is at index 1 with no banner ahead.
    let banner_gone_one = vec![user_entry(9), user_entry(10), user_entry(11)];
    assert_eq!(resolve_anchor(&anchor, &banner_gone_one), Some(1));

    // Banner flipped with no prepend: do not jump past the banner.
    let no_prepend = vec![banner_entry(true), user_entry(10), user_entry(11)];
    assert_eq!(resolve_anchor(&anchor, &no_prepend), None);

    // Banner removed with no prepend: splice already puts index 0 at old[1].
    let banner_gone_none = vec![user_entry(10), user_entry(11)];
    assert_eq!(resolve_anchor(&anchor, &banner_gone_none), None);
}

#[test]
fn non_banner_anchor_resolves_to_new_index_after_head_eviction() {
    use super::super::diff::{ScrollAnchorKey, capture_anchor, resolve_anchor};

    let old = vec![
        banner_entry(false),
        user_entry(1),
        user_entry(2),
        user_entry(3),
    ];
    let anchor = capture_anchor(&old, 3).expect("captured");
    assert_eq!(anchor, ScrollAnchorKey::Item(TimelineKey::User(3)));

    let new = vec![
        banner_entry(false),
        user_entry(2),
        user_entry(3),
        user_entry(4),
    ];
    assert_eq!(resolve_anchor(&anchor, &new), Some(2));
    // Sentinel offset past the end of entries yields no anchor.
    assert_eq!(capture_anchor(&old, old.len()), None);
}
