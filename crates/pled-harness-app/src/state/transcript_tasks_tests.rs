use std::path::PathBuf;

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
    t.upsert(backgrounded_call(1, "tsk_a"));
    t.upsert(backgrounded_call(2, "tsk_b"));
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
