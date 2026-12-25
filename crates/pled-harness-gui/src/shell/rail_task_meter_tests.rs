use std::path::PathBuf;

use pled_harness_types::{
    AgentId, ProgressSource, SessionId, TaskId, TaskInfo, TaskProgress, TaskStatus,
};

use super::{TaskMeter, task_meter};

fn task(status: TaskStatus, progress: Option<TaskProgress>, exit_code: Option<i32>) -> TaskInfo {
    TaskInfo {
        id: TaskId::new("t1"),
        session: SessionId::new("s1"),
        owner: AgentId::main(),
        label: "scp model".to_owned(),
        command: "scp model host:".to_owned(),
        cwd: PathBuf::from("/work"),
        status,
        backgrounded: true,
        exit_code,
        started_at_ms: 1000,
        ended_at_ms: status.is_terminal().then_some(2000),
        progress,
        warnings: 0,
        errors: 0,
        output_path: PathBuf::from("/tmp/t1.out"),
        output_bytes: 0,
        acked: false,
        timed_out: false,
    }
}

fn progress(percent: Option<f32>, message: Option<&str>, source: ProgressSource) -> TaskProgress {
    TaskProgress {
        current: None,
        total: None,
        percent,
        message: message.map(str::to_owned),
        source,
        updated_at_ms: 1,
    }
}

#[test]
fn a_known_percent_draws_a_bar() {
    let running = task(
        TaskStatus::Running,
        Some(progress(Some(45.0), None, ProgressSource::Parsed)),
        None,
    );
    assert_eq!(
        task_meter(&running),
        TaskMeter::Bar {
            fraction: 0.45,
            label: "45%".into()
        }
    );
}

#[test]
fn counts_make_a_bar_and_keep_their_label() {
    let mut p = progress(None, None, ProgressSource::Parsed);
    p.current = Some(1);
    p.total = Some(4);
    let meter = task_meter(&task(TaskStatus::Running, Some(p), None));
    assert_eq!(
        meter,
        TaskMeter::Bar {
            fraction: 0.25,
            label: "1/4".into()
        }
    );
    assert_eq!(meter.label(), "1/4");
    assert_eq!(meter.fraction(), Some(0.25));
}

#[test]
fn a_measured_rate_is_text_without_a_bar() {
    let running = task(
        TaskStatus::Running,
        Some(progress(None, Some("≈ 42 MB/s"), ProgressSource::Measured)),
        None,
    );
    let meter = task_meter(&running);
    assert_eq!(meter, TaskMeter::Label("≈ 42 MB/s".into()));
    assert_eq!(meter.fraction(), None);
}

#[test]
fn nothing_known_is_idle() {
    let meter = task_meter(&task(TaskStatus::Running, None, None));
    assert_eq!(meter, TaskMeter::Idle);
    assert_eq!(meter.label(), "");
}

#[test]
fn an_ended_task_shows_its_outcome_not_a_bar() {
    let done = task(
        TaskStatus::Completed,
        Some(progress(Some(100.0), None, ProgressSource::Parsed)),
        Some(0),
    );
    assert_eq!(task_meter(&done), TaskMeter::Label("exit 0".into()));
    let failed = task(TaskStatus::Failed, None, Some(2));
    assert_eq!(task_meter(&failed), TaskMeter::Label("exit 2".into()));
    assert_eq!(
        task_meter(&task(TaskStatus::Killed, None, None)),
        TaskMeter::Label("killed".into())
    );
    assert_eq!(
        task_meter(&task(TaskStatus::Completed, None, None)),
        TaskMeter::Label("done".into())
    );
    assert_eq!(
        task_meter(&task(TaskStatus::Failed, None, None)),
        TaskMeter::Label("failed".into())
    );
}

#[test]
fn a_finished_task_does_not_keep_its_stale_progress() {
    let mut p = progress(None, None, ProgressSource::Parsed);
    p.current = Some(15);
    p.total = Some(16);
    let meter = task_meter(&task(TaskStatus::Completed, Some(p), Some(0)));
    assert_eq!(meter, TaskMeter::Label("exit 0".into()));
    assert_eq!(meter.fraction(), None);
}

#[test]
fn a_timed_out_task_without_an_exit_code_says_so() {
    let mut timed_out = task(TaskStatus::Failed, None, None);
    timed_out.timed_out = true;
    assert_eq!(task_meter(&timed_out), TaskMeter::Label("timed out".into()));
}
