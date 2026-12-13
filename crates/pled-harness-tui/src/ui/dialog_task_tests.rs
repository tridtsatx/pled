//! A finished background task's card with what the task printed.

use std::time::Instant;

use pled_harness_app::state::task_output::TaskOutputTail;
use pled_harness_types::{CallId, TaskStatus};

use super::plain::line_text;
use super::*;

const WIDTH: u16 = 70;

fn finished_task(id: &str, exit_code: i32) -> pled_harness_types::TaskInfo {
    pled_harness_types::TaskInfo {
        id: TaskId::new(id),
        session: pled_harness_types::SessionId::new("ses_1"),
        owner: pled_harness_types::AgentId::main(),
        label: "build".into(),
        command: "make".into(),
        cwd: std::path::PathBuf::new(),
        status: if exit_code == 0 {
            TaskStatus::Completed
        } else {
            TaskStatus::Failed
        },
        backgrounded: true,
        exit_code: Some(exit_code),
        started_at_ms: 1,
        ended_at_ms: Some(2),
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: std::path::PathBuf::new(),
        output_bytes: 0,
        acked: false,
        timed_out: false,
    }
}

fn transcript_with_call(task: &str) -> Transcript {
    let mut t = Transcript::new(10);
    t.upsert(
        pled_harness_types::TranscriptItem {
            seq: 1,
            agent: pled_harness_types::AgentId::main(),
            ts_ms: 1,
            kind: TranscriptKind::ToolCall {
                call_id: CallId::new("c1"),
                name: "bash".into(),
                title: "bash make".into(),
                intent: None,
                status: ToolStatus::Backgrounded,
                preview: format!("task {task} running in background"),
                diff: None,
                duration_ms: Some(5_000),
                task: Some(TaskId::new(task)),
            },
        },
        Instant::now(),
    );
    t
}

/// The frame as the dialog draws it, `height` rows tall.
fn frame(t: &mut Transcript, height: u16) -> String {
    let opts = pled_harness_render::RenderOptions::new(WIDTH, false);
    super::prepare(Rect::new(0, 0, WIDTH, height), t, &opts, 0, 0)
        .lines
        .iter()
        .map(line_text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn tail(text: &str) -> TaskOutputTail {
    TaskOutputTail {
        text: text.to_owned(),
        cut: false,
    }
}

/// Lands the output the card asked for, as the daemon's answer would.
fn land(t: &mut Transcript, task: &str, output: TaskOutputTail) {
    let id = TaskId::new(task);
    assert_eq!(t.task_tails.take_requests(), vec![id.clone()]);
    t.apply_task_tail(&id, Some(output));
}

#[test]
fn a_running_task_asks_for_nothing_and_a_finished_one_asks_once_it_is_drawn() {
    let mut t = transcript_with_call("tsk_1");
    assert!(frame(&mut t, 20).contains("task tsk_1 running in background"));
    assert!(t.task_tails.take_requests().is_empty());

    assert!(t.apply_task_update(&finished_task("tsk_1", 0)));
    let before = frame(&mut t, 20);
    assert!(before.contains("task tsk_1 exit 0"), "{before}");
    assert_eq!(t.task_tails.take_requests(), vec![TaskId::new("tsk_1")]);

    // Drawn again before the answer: still one read.
    frame(&mut t, 20);
    assert!(t.task_tails.take_requests().is_empty());
}

#[test]
fn the_card_shows_the_tail_above_the_outcome_once_it_has_landed() {
    let mut t = transcript_with_call("tsk_1");
    t.apply_task_update(&finished_task("tsk_1", 0));
    frame(&mut t, 20);
    land(
        &mut t,
        "tsk_1",
        tail("compiling\n\x1b[32mdone\x1b[0m in 3s"),
    );

    let text = frame(&mut t, 20);
    assert!(!text.contains('\x1b'), "{text}");
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {text}"))
    };
    assert!(at("compiling") < at("done in 3s"));
    assert!(at("done in 3s") < at("task tsk_1 exit 0"));
    assert!(!text.contains("running in background"), "{text}");
}

#[test]
fn a_failed_task_folds_long_output_to_its_end_and_keeps_the_outcome() {
    let mut t = transcript_with_call("tsk_1");
    t.apply_task_update(&finished_task("tsk_1", 2));
    frame(&mut t, 30);
    let lines: Vec<String> = (1..=40).map(|n| format!("line {n}")).collect();
    land(&mut t, "tsk_1", tail(&lines.join("\n")));

    let text = frame(&mut t, 30);
    assert!(text.contains("line 40"), "{text}");
    assert!(!text.contains("line 2\n"), "{text}");
    assert!(text.contains("more lines"), "{text}");
    assert!(text.contains("task tsk_1 exit 2"), "{text}");
}

#[test]
fn a_cut_tail_says_so() {
    let mut t = transcript_with_call("tsk_1");
    t.apply_task_update(&finished_task("tsk_1", 0));
    frame(&mut t, 20);
    land(
        &mut t,
        "tsk_1",
        TaskOutputTail {
            text: "last".into(),
            cut: true,
        },
    );
    let text = frame(&mut t, 20);
    assert!(text.contains("[earlier output cut]"), "{text}");
}

#[test]
fn a_card_scrolled_out_of_the_viewport_is_not_asked_for() {
    let mut t = transcript_with_call("tsk_1");
    t.apply_task_update(&finished_task("tsk_1", 0));
    // A long answer below the card pushes it out of a short viewport.
    t.upsert(
        pled_harness_types::TranscriptItem {
            seq: 2,
            agent: pled_harness_types::AgentId::main(),
            ts_ms: 2,
            kind: TranscriptKind::Assistant {
                text: (0..60).map(|n| format!("row {n}\n\n")).collect(),
                complete: true,
            },
        },
        Instant::now(),
    );
    frame(&mut t, 6);
    assert!(t.task_tails.take_requests().is_empty());

    // Scrolled to the top: the view holds on to the cell at its first line.
    t.scroll_from_bottom = usize::MAX;
    t.first_visible_line = 0;
    frame(&mut t, 6);
    assert_eq!(t.task_tails.take_requests(), vec![TaskId::new("tsk_1")]);
}
