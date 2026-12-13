use pled_harness_types::{CallId, TaskId};

use super::*;

fn backgrounded(task: Option<&str>) -> TranscriptKind {
    TranscriptKind::ToolCall {
        call_id: CallId::new("c1"),
        name: "bash".into(),
        title: "bash sleep 9".into(),
        intent: None,
        status: ToolStatus::Backgrounded,
        preview: "task tsk_14 running in background".into(),
        diff: None,
        duration_ms: Some(5_000),
        task: task.map(TaskId::new),
    }
}

fn outcome(status: TaskStatus, exit_code: Option<i32>) -> TaskOutcome {
    TaskOutcome {
        status,
        exit_code,
        timed_out: false,
    }
}

fn status_and_preview(kind: &TranscriptKind) -> (ToolStatus, &str) {
    match kind {
        TranscriptKind::ToolCall {
            status, preview, ..
        } => (*status, preview),
        other => panic!("expected a tool call, got {other:?}"),
    }
}

#[test]
fn an_ended_task_turns_the_call_into_its_outcome() {
    let call = backgrounded(Some("tsk_14"));
    let ok = ended_call(&call, outcome(TaskStatus::Completed, Some(0)), None).expect("ended");
    assert_eq!(
        status_and_preview(&ok),
        (ToolStatus::Ok, "task tsk_14 exit 0")
    );
    let failed = ended_call(&call, outcome(TaskStatus::Failed, Some(1)), None).expect("ended");
    assert_eq!(
        status_and_preview(&failed),
        (ToolStatus::Error, "task tsk_14 exit 1")
    );
    let killed = ended_call(&call, outcome(TaskStatus::Killed, None), None).expect("ended");
    assert_eq!(
        status_and_preview(&killed),
        (ToolStatus::Error, "task tsk_14 killed")
    );
}

#[test]
fn a_running_task_or_a_call_without_one_stays_as_recorded() {
    let done = outcome(TaskStatus::Completed, Some(0));
    assert!(
        ended_call(
            &backgrounded(Some("tsk_14")),
            outcome(TaskStatus::Running, None),
            None
        )
        .is_none()
    );
    assert!(ended_call(&backgrounded(None), done, None).is_none());
}

fn tail(text: &str, cut: bool) -> TaskOutputTail {
    TaskOutputTail {
        text: text.to_owned(),
        cut,
    }
}

#[test]
fn the_tail_comes_before_the_outcome_that_closes_the_card() {
    let call = backgrounded(Some("tsk_14"));
    let done = outcome(TaskStatus::Completed, Some(0));
    let ended = ended_call(&call, done, Some(&tail("one\ntwo\n\n", false))).expect("ended");
    assert_eq!(
        status_and_preview(&ended),
        (ToolStatus::Ok, "one\ntwo\ntask tsk_14 exit 0")
    );
    let cut = ended_call(&call, done, Some(&tail("one", true))).expect("ended");
    assert_eq!(
        status_and_preview(&cut),
        (
            ToolStatus::Ok,
            "[earlier output cut]\none\ntask tsk_14 exit 0"
        )
    );
}

#[test]
fn a_silent_task_keeps_the_outcome_row_alone() {
    let call = backgrounded(Some("tsk_14"));
    let done = outcome(TaskStatus::Completed, Some(0));
    let ended = ended_call(&call, done, Some(&tail(" \n", false))).expect("ended");
    assert_eq!(
        status_and_preview(&ended),
        (ToolStatus::Ok, "task tsk_14 exit 0")
    );
}
