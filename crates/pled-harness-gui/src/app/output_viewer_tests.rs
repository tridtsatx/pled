use pled_harness_types::TOOL_OUTPUT_TAIL;

use super::*;

fn page(offset: u64, text: &str, next: Option<u64>, total: u64) -> ToolOutputPage {
    ToolOutputPage {
        agent: AgentId::main(),
        call_id: CallId::new("call_1"),
        offset,
        next,
        total_bytes: total,
        task: Some(TaskId::new("tsk_1")),
        text: text.to_owned(),
    }
}

fn viewer() -> OutputViewer {
    OutputViewer::new(AgentId::main(), CallId::new("call_1"))
}

#[test]
fn opening_asks_for_the_start_once() {
    let mut viewer = viewer();
    assert_eq!(viewer.open(), Some(0));
    assert!(viewer.is_loading());
    assert_eq!(viewer.open(), None, "one read at a time");
}

#[test]
fn next_and_prev_walk_the_pages_by_the_offsets_they_came_from() {
    let mut viewer = viewer();
    viewer.open();
    assert!(viewer.apply(page(0, "a\n", Some(2), 6)));
    assert!(!viewer.can(PageNav::Prev) && !viewer.can(PageNav::First));

    assert_eq!(viewer.go(PageNav::Next), Some(2));
    assert!(viewer.apply(page(2, "b\n", Some(4), 6)));
    assert_eq!(viewer.go(PageNav::Next), Some(4));
    assert!(viewer.apply(page(4, "c\n", None, 6)));
    assert!(!viewer.can(PageNav::Next) && !viewer.can(PageNav::Last));

    assert_eq!(viewer.go(PageNav::Prev), Some(2));
    assert!(viewer.apply(page(2, "b\n", Some(4), 6)));
    assert_eq!(viewer.go(PageNav::Prev), Some(0));
    assert!(viewer.apply(page(0, "a\n", Some(2), 6)));
    assert!(!viewer.can(PageNav::Prev), "back at the start");
}

#[test]
fn last_asks_for_the_tail_and_first_returns_to_the_start() {
    let mut viewer = viewer();
    viewer.open();
    viewer.apply(page(0, "a\n", Some(2), 100));
    assert_eq!(viewer.go(PageNav::Last), Some(TOOL_OUTPUT_TAIL));
    viewer.apply(page(90, "z\n", None, 100));
    // A tail page leaves no way back but the start: nothing is guessed about what precedes it.
    assert!(!viewer.can(PageNav::Prev));
    assert_eq!(viewer.go(PageNav::First), Some(0));
}

#[test]
fn a_failed_read_keeps_the_page_and_the_way_back() {
    let mut viewer = viewer();
    viewer.open();
    viewer.apply(page(0, "a\n", Some(2), 6));
    viewer.go(PageNav::Next);
    viewer.fail("daemon gone".into());
    assert!(!viewer.is_loading());
    assert_eq!(viewer.error(), Some("daemon gone"));
    assert_eq!(viewer.page().map(|p| p.page.offset), Some(0));
    assert_eq!(viewer.go(PageNav::Next), Some(2), "can retry");
    assert_eq!(viewer.error(), None);
}

#[test]
fn a_page_nobody_asked_for_is_dropped() {
    let mut viewer = viewer();
    assert!(
        !viewer.apply(page(0, "a\n", None, 2)),
        "no request in flight"
    );
    viewer.open();
    let mut other = page(0, "a\n", None, 2);
    other.call_id = CallId::new("call_2");
    assert!(!viewer.apply(other));
    assert!(viewer.page().is_none());
}

#[test]
fn page_text_is_cut_into_lines_without_escape_codes() {
    let mut viewer = viewer();
    viewer.open();
    viewer.apply(page(0, "\x1b[31mred\x1b[0m\nplain\n", None, 20));
    let lines = &viewer.page().expect("page").lines;
    assert_eq!(lines, &["red", "plain"]);
}

#[test]
fn the_label_names_the_range_and_a_stored_fallback() {
    let mut viewer = viewer();
    viewer.open();
    viewer.apply(page(0, &"x".repeat(2048), Some(2048), 4096));
    assert_eq!(
        viewer.range_label().as_deref(),
        Some("0 B – 2.0 KiB of 4.0 KiB")
    );
    viewer.go(PageNav::Next);
    let mut stored = page(2048, "tail", None, 4096);
    stored.task = None;
    viewer.apply(stored);
    assert!(
        viewer
            .range_label()
            .is_some_and(|label| label.contains("stored result"))
    );
}

#[test]
fn bytes_format_by_magnitude() {
    assert_eq!(format_bytes(999), "999 B");
    assert_eq!(format_bytes(1536), "1.5 KiB");
    assert_eq!(format_bytes(3 * 1024 * 1024), "3.0 MiB");
}
