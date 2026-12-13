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
