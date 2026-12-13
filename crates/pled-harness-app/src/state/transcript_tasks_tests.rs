use std::path::PathBuf;
use std::time::Instant;

use pled_harness_types::{
    AgentId, CallId, SessionId, TaskId, TaskInfo, TaskStatus, ToolStatus, TranscriptItem,
};

use super::*;

fn task(id: &str, status: TaskStatus, exit_code: Option<i32>) -> TaskInfo {
    TaskInfo {
        id: TaskId::new(id),
        session: SessionId::new("ses_1"),
        owner: AgentId::main(),
        label: "pgrep".into(),
        command: "pgrep -x dota2".into(),
        cwd: PathBuf::from("/repo"),
        status,
        backgrounded: true,
        exit_code,
        started_at_ms: 1,
        ended_at_ms: status.is_terminal().then_some(2),
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: PathBuf::from("/tmp/t.log"),
        output_bytes: 0,
        acked: false,
        timed_out: false,
    }
}

fn backgrounded_call(seq: u64, task: &str) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: seq,
        kind: TranscriptKind::ToolCall {
            call_id: CallId::new(format!("call_{seq}")),
            name: "bash".into(),
            title: "bash sleep 9".into(),
            intent: None,
            status: ToolStatus::Backgrounded,
            preview: format!("task {task} running in background"),
            diff: None,
            duration_ms: None,
            task: Some(TaskId::new(task)),
        },
    }
}

#[test]
fn a_finished_task_bumps_only_the_cells_that_name_it() {
    let mut t = Transcript::<()>::new(10);
    let now = Instant::now();
    t.upsert(backgrounded_call(1, "tsk_a"), now);
    t.upsert(backgrounded_call(2, "tsk_b"), now);
    let before: Vec<u32> = t.cells.iter().map(|c| c.version).collect();

    let running = task("tsk_a", TaskStatus::Running, None);
    assert!(
        !t.apply_task_update(&running),
        "a running task changes nothing"
    );

    let done = task("tsk_a", TaskStatus::Completed, Some(0));
    assert!(t.apply_task_update(&done));
    assert_eq!(t.task_outcome(&done.id), Some(done.outcome()));
    let after: Vec<u32> = t.cells.iter().map(|c| c.version).collect();
    assert_ne!(before[0], after[0]);
    assert_eq!(before[1], after[1]);

    // The output a finished task still reports changes nothing; a different
    // outcome does.
    let mut again = done.clone();
    again.output_bytes = 99;
    assert!(!t.apply_task_update(&again));
    assert!(t.apply_task_update(&task("tsk_a", TaskStatus::Failed, Some(1))));
}

#[test]
fn a_snapshot_replaces_the_outcomes_with_the_finished_backgrounded_ones() {
    let mut t = Transcript::<()>::new(10);
    t.apply_task_update(&task("tsk_old", TaskStatus::Completed, Some(0)));
    let mut foreground = task("tsk_fg", TaskStatus::Completed, Some(0));
    foreground.backgrounded = false;

    t.seed_task_outcomes(&[
        task("tsk_new", TaskStatus::Failed, Some(2)),
        task("tsk_run", TaskStatus::Running, None),
        foreground,
    ]);

    assert!(t.task_outcome(&TaskId::new("tsk_old")).is_none());
    assert!(t.task_outcome(&TaskId::new("tsk_run")).is_none());
    assert!(t.task_outcome(&TaskId::new("tsk_fg")).is_none());
    assert_eq!(
        t.task_outcome(&TaskId::new("tsk_new")).map(|o| o.label()),
        Some("exit 2".to_owned())
    );
}

/// A transcript of one backgrounded call per task, each drawn on two lines
/// (`a` on 0..2, `b` on 2..4, ...), as the draw pass lays them out.
fn laid_out(tasks: &[&str]) -> Transcript<()> {
    let mut t = Transcript::<()>::new(10);
    let now = Instant::now();
    for (n, task) in tasks.iter().enumerate() {
        t.upsert(backgrounded_call(n as u64 + 1, task), now);
        t.cell_lines.push((n as u64 + 1, n * 2, n * 2 + 2));
        t.cell_line_index.insert(n as u64 + 1, n);
    }
    t
}

#[test]
fn only_finished_tasks_with_a_card_on_screen_ask_for_their_output() {
    let mut t = laid_out(&["tsk_a", "tsk_b", "tsk_c"]);
    t.apply_task_update(&task("tsk_a", TaskStatus::Completed, Some(0)));
    t.apply_task_update(&task("tsk_b", TaskStatus::Completed, Some(0)));
    t.apply_task_update(&task("tsk_c", TaskStatus::Running, None));

    // Lines 2..4 show the second card only.
    t.want_task_tails(2..4);
    assert_eq!(t.task_tails.take_requests(), vec![TaskId::new("tsk_b")]);

    // The first card scrolls in; the second is already being read.
    t.want_task_tails(0..4);
    assert_eq!(t.task_tails.take_requests(), vec![TaskId::new("tsk_a")]);
}

#[test]
fn a_landed_tail_redraws_the_cards_that_name_the_task() {
    let mut t = laid_out(&["tsk_a", "tsk_b"]);
    t.apply_task_update(&task("tsk_a", TaskStatus::Completed, Some(0)));
    t.want_task_tails(0..4);
    let before: Vec<u32> = t.cells.iter().map(|c| c.version).collect();

    let tail = TaskOutputTail {
        text: "hello".into(),
        cut: false,
    };
    t.apply_task_tail(&TaskId::new("tsk_a"), Some(tail.clone()));
    let after: Vec<u32> = t.cells.iter().map(|c| c.version).collect();
    assert_ne!(before[0], after[0]);
    assert_eq!(before[1], after[1]);
    assert_eq!(t.task_tails.get(&TaskId::new("tsk_a")), Some(&tail));
}

#[test]
fn a_failed_read_still_redraws_and_is_not_asked_again() {
    let mut t = laid_out(&["tsk_a"]);
    t.apply_task_update(&task("tsk_a", TaskStatus::Completed, Some(0)));
    t.want_task_tails(0..2);
    t.task_tails.take_requests();
    t.apply_task_tail(&TaskId::new("tsk_a"), None);
    t.want_task_tails(0..2);
    assert!(t.task_tails.take_requests().is_empty());
}

#[test]
fn a_reset_forgets_the_tails() {
    let mut t = laid_out(&["tsk_a"]);
    t.apply_task_update(&task("tsk_a", TaskStatus::Completed, Some(0)));
    t.want_task_tails(0..2);
    t.apply_task_tail(&TaskId::new("tsk_a"), Some(TaskOutputTail::default()));
    assert_eq!(t.task_tails.len(), 1);
    t.reset(Vec::new(), false);
    assert!(t.task_tails.is_empty());
}
