use pled_harness_types::{TaskOutcome, TaskStatus};

use super::*;

fn chip_for(outcome: Option<TaskOutcome>) -> (ChipTone, String) {
    let mut task = BackgroundTaskMeta::new("tsk_a84200000014");
    task.outcome = outcome;
    background_chip(&task)
}

fn ended(status: TaskStatus, exit_code: Option<i32>) -> Option<TaskOutcome> {
    Some(TaskOutcome {
        status,
        exit_code,
        timed_out: false,
    })
}

#[test]
fn the_chip_follows_the_task_not_the_recorded_status() {
    assert_eq!(
        chip_for(None),
        (ChipTone::Cyan, "task a84200000014 · running".to_owned())
    );
    assert_eq!(
        chip_for(ended(TaskStatus::Completed, Some(0))),
        (ChipTone::Green, "task a84200000014 · exit 0".to_owned())
    );
    assert_eq!(
        chip_for(ended(TaskStatus::Failed, Some(1))),
        (ChipTone::Red, "task a84200000014 · exit 1".to_owned())
    );
    assert_eq!(
        chip_for(ended(TaskStatus::Killed, None)),
        (ChipTone::Yellow, "task a84200000014 · killed".to_owned())
    );
}

fn tail(text: &str, cut: bool) -> Option<TaskTailState> {
    Some(TaskTailState::Loaded(TaskTail {
        text: text.to_owned(),
        cut,
    }))
}

fn meta(outcome: Option<TaskOutcome>, tail: Option<TaskTailState>) -> BackgroundTaskMeta {
    let mut task = BackgroundTaskMeta::new("tsk_a84200000014");
    task.outcome = outcome;
    task.tail = tail;
    task
}

#[test]
fn a_running_task_keeps_the_live_body_whatever_tail_it_has() {
    assert_eq!(background_body(&meta(None, None)), BackgroundBody::Live);
    assert_eq!(
        background_body(&meta(None, tail("half", false))),
        BackgroundBody::Live
    );
    let still = TaskOutcome {
        status: TaskStatus::Running,
        exit_code: None,
        timed_out: false,
    };
    assert_eq!(
        background_body(&meta(Some(still), None)),
        BackgroundBody::Live
    );
}

#[test]
fn an_ended_task_shows_its_outcome_and_waits_for_its_output() {
    assert_eq!(
        background_body(&meta(ended(TaskStatus::Completed, Some(0)), None)),
        BackgroundBody::Ended {
            outcome: "exit 0".to_owned(),
            output: EndedOutput::Loading,
        }
    );
}

#[test]
fn an_ended_task_shows_the_tail_it_printed() {
    assert_eq!(
        background_body(&meta(
            ended(TaskStatus::Failed, Some(2)),
            tail("error: boom", true)
        )),
        BackgroundBody::Ended {
            outcome: "exit 2".to_owned(),
            output: EndedOutput::Text {
                text: "error: boom",
                cut: true
            },
        }
    );
}

#[test]
fn an_ended_task_that_printed_nothing_says_so() {
    assert_eq!(
        background_body(&meta(
            ended(TaskStatus::Completed, Some(0)),
            tail(" \n", false)
        )),
        BackgroundBody::Ended {
            outcome: "exit 0".to_owned(),
            output: EndedOutput::Empty,
        }
    );
}

#[test]
fn an_unavailable_tail_does_not_spin_on_loading() {
    assert_eq!(
        background_body(&meta(
            ended(TaskStatus::Completed, Some(0)),
            Some(TaskTailState::Unavailable(Some(
                "task not found".to_owned()
            )))
        )),
        BackgroundBody::Ended {
            outcome: "exit 0".to_owned(),
            output: EndedOutput::Unavailable,
        }
    );
}
