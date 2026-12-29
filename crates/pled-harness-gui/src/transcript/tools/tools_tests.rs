use pled_harness_types::TranscriptItem;
use pled_harness_types::ids::{AgentId, CallId};
use pled_harness_types::transcript::{ToolStatus, TranscriptKind};

use super::*;

#[test]
fn running_rows_animate_only_inside_live_work() {
    let running = ToolCallRow::new("c1", "bash", ToolRowStatus::Running);
    assert!(running.animates(true));
    assert!(
        !running.animates(false),
        "stuck Running after the turn stays still"
    );
    assert!(!ToolCallRow::new("c2", "bash", ToolRowStatus::Ok).animates(true));

    let edit = ToolCallRow::new("c3", "edit", ToolRowStatus::Running);
    assert!(edit.awaits_diff(true));
    assert!(!edit.awaits_diff(false));
    assert!(
        !edit.clone().diff_stats(1, 0).awaits_diff(true),
        "diff arrived"
    );
    assert!(!running.awaits_diff(true), "only edits wait for a diff");

    let group = ToolGroup::from_items(vec![
        ToolCallRow::new("g1", "grep", ToolRowStatus::Ok),
        ToolCallRow::new("g2", "read", ToolRowStatus::Running),
    ]);
    assert!(group.animates(true));
    assert!(!group.animates(false));
}

#[test]
fn groups_search_read_list() {
    let items = [
        TranscriptItem {
            seq: 1,
            agent: AgentId::main(),
            ts_ms: 100,
            kind: TranscriptKind::ToolCall {
                call_id: CallId::new("call_a"),
                name: "grep".to_owned(),
                title: "grep SURFACE_MIX".to_owned(),
                intent: Some("2 matches".to_owned()),
                status: ToolStatus::Ok,
                preview: "src/theme.rs:10: const SURFACE_MIX: f32 = 0.35;".to_owned(),
                diff: None,
                duration_ms: Some(12),
                task: None,
            },
        },
        TranscriptItem {
            seq: 2,
            agent: AgentId::main(),
            ts_ms: 110,
            kind: TranscriptKind::ToolCall {
                call_id: CallId::new("call_b"),
                name: "read".to_owned(),
                title: "read src/theme.rs".to_owned(),
                intent: None,
                status: ToolStatus::Running,
                preview: "{\"path\": \"src/theme.rs\"}".to_owned(),
                diff: None,
                duration_ms: None,
                task: None,
            },
        },
        TranscriptItem {
            seq: 3,
            agent: AgentId::main(),
            ts_ms: 120,
            kind: TranscriptKind::ToolCall {
                call_id: CallId::new("call_c"),
                name: "bash".to_owned(),
                title: "bash git status".to_owned(),
                intent: None,
                status: ToolStatus::Ok,
                preview: "On branch feat/gui\nnothing to commit, working tree clean\n[exit code 0]"
                    .to_owned(),
                diff: None,
                duration_ms: Some(25),
                task: None,
            },
        },
    ];

    let rows: Vec<ToolCallRow> = items
        .iter()
        .filter_map(ToolCallRow::from_transcript_item)
        .collect();
    assert_eq!(rows.len(), 3);

    let grouped = group_consecutive_calls(rows);
    assert_eq!(grouped.len(), 2);
    match &grouped[0] {
        GroupedTranscriptEntry::Group(g) => {
            assert_eq!(g.summary, "1 search · 1 read");
            assert!(g.is_live());
        }
        GroupedTranscriptEntry::Single(_) => panic!("expected explore group"),
    }
    match &grouped[1] {
        GroupedTranscriptEntry::Single(bash) => {
            assert_eq!(bash.exit_code, Some(0));
            let parsed = parse_command_output(bash.command.as_deref().unwrap_or(""), &bash.output)
                .expect("parses git status");
            assert!(matches!(parsed, CommandOutput::GitStatus(_)));
        }
        GroupedTranscriptEntry::Group(_) => panic!("expected standalone bash row"),
    }
}

#[test]
fn output_cap_constants_bound_large_outputs() {
    let mut big = String::new();
    for i in 0..600 {
        big.push_str(&format!("line {i}\n"));
    }
    let capped = cap_output(&big, MAX_EXPANDED_LINES, MAX_EXPANDED_BYTES);
    assert!(capped.truncated);
    assert_eq!(capped.shown_lines, MAX_EXPANDED_LINES);
    assert_eq!(capped.total_lines, 600);
    assert!(capped.shown_bytes <= MAX_EXPANDED_BYTES);
}

#[test]
fn header_line_is_one_line() {
    use super::tool_row::header_line;
    assert_eq!(header_line("src/main.rs"), "src/main.rs");
    assert_eq!(header_line("  set -e\nD=/tmp/x; rm -rf $D"), "set -e …");
    assert_eq!(header_line("meta line 1\r\nmeta line 2"), "meta line 1 …");
    assert_eq!(header_line("\n\n  only\n\n"), "only");
    assert_eq!(header_line(""), "");
}

/// Regression: an Edit deep in a ~435-line file (modeled on a real `tool_inspections` record:
/// `413,414c413,420`, `418a425,427`, `421a431`, `425a436`) rendered `+0 -0` with only identical
/// context, because each side was line-capped to `MAX_EXPANDED_LINES` before diffing.
#[test]
fn patch_diff_covers_changes_past_the_expanded_line_cap() {
    use super::model::ToolPatch;
    use super::tool_row_kinds::patch_diff_texts;
    use crate::widgets::{DiffBlock, DiffDocument, DiffRowKind};

    let before_lines: Vec<String> = (1..=435)
        .map(|n| format!("    let line_{n} = compute({n});"))
        .collect();
    let mut after_lines = Vec::new();
    for (ix, line) in before_lines.iter().enumerate() {
        let n = ix + 1;
        match n {
            413 => {
                for k in 0..8 {
                    after_lines.push(format!("    let replaced_{k} = rework({k});"));
                }
            }
            414 => {}
            _ => after_lines.push(line.clone()),
        }
        let extra = match n {
            418 => 3,
            421 | 425 => 1,
            _ => 0,
        };
        for k in 0..extra {
            after_lines.push(format!("    inserted_after_{n}_{k}();"));
        }
    }
    let before = before_lines.join("\n") + "\n";
    let after = after_lines.join("\n") + "\n";
    assert!(before.lines().count() > MAX_EXPANDED_LINES);

    let patch = ToolPatch {
        path: "crates/pled-harness-core/src/turn/external.rs".into(),
        before: Some(before.clone()),
        after: Some(after.clone()),
        diff_stats: None,
        truncated: false,
        binary: false,
    };
    let (old, new) = patch_diff_texts(&patch);
    assert_eq!((old, new), (before.as_str(), after.as_str()));

    let doc = DiffDocument::from_texts(old, new, None, Some(&patch.path));
    assert_eq!((doc.stats.additions, doc.stats.deletions), (13, 2));
    let first_change = doc
        .blocks
        .iter()
        .flat_map(|block| match block {
            DiffBlock::Rows(rows) => rows.as_slice(),
            DiffBlock::Collapsed { .. } => &[],
        })
        .find(|row| row.kind != DiffRowKind::Context)
        .expect("changed rows are visible");
    assert_eq!(first_change.old_line, Some(413));
}

#[gpui::test]
fn expanded_bash_tool_row_stays_within_container_and_wraps_output(cx: &mut gpui::TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::prelude::*;
    use gpui::{Bounds, Context, Pixels, Window, canvas, div, px};

    use crate::theme::{Theme, ThemeMode};

    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));

    struct BashRowHost {
        row: ToolCallRow,
        container: Rc<RefCell<Bounds<Pixels>>>,
        card_bounds: Rc<RefCell<Bounds<Pixels>>>,
    }

    impl Render for BashRowHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let c_slot = self.container.clone();
            let r_slot = self.card_bounds.clone();
            div()
                .relative()
                .w(px(360.0))
                .flex()
                .flex_col()
                .child(
                    canvas(
                        move |bounds, _, _| *c_slot.borrow_mut() = bounds,
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    div()
                        .relative()
                        .w_full()
                        .min_w_0()
                        .child(
                            canvas(
                                move |bounds, _, _| *r_slot.borrow_mut() = bounds,
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .child(
                            ToolRow::new("bash-wrap-test", self.row.clone())
                                .open(true)
                                .live(false),
                        ),
                )
        }
    }

    let mut row = ToolCallRow::new("call_sleep", "bash", ToolRowStatus::Failed);
    row.command = Some("sleep 0".to_owned());
    row.output = "Waiting refused: background work is still running. Do NOT sleep or poll for it; stop calling tools and wait for the completion wakeup message.".to_owned();

    let container = Rc::new(RefCell::new(Bounds::default()));
    let card_bounds = Rc::new(RefCell::new(Bounds::default()));
    let window = cx.add_window({
        let container = container.clone();
        let card_bounds = card_bounds.clone();
        move |_, _| BashRowHost {
            row,
            container,
            card_bounds,
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();

    let c = *container.borrow();
    let r = *card_bounds.borrow();
    assert!(
        r.right() <= c.right() + px(0.5),
        "expanded Bash ToolRow overflowed container: row={r:?} container={c:?}"
    );
    assert!(
        r.size.height > px(160.0),
        "expected wrapped multi-line bash output inside expanded card, got height={:?}",
        r.size.height
    );
}
