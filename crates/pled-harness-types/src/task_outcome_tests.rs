use super::TaskOutcome;
use crate::state::TaskStatus;

fn outcome(status: TaskStatus, exit_code: Option<i32>, timed_out: bool) -> TaskOutcome {
    TaskOutcome {
        status,
        exit_code,
        timed_out,
    }
}

#[test]
fn label_follows_status_and_exit_code() {
    let cases = [
        (outcome(TaskStatus::Running, None, false), "running"),
        (outcome(TaskStatus::Completed, Some(0), false), "exit 0"),
        (outcome(TaskStatus::Failed, Some(1), false), "exit 1"),
        (outcome(TaskStatus::Completed, None, false), "done"),
        (outcome(TaskStatus::Failed, None, false), "failed"),
        (outcome(TaskStatus::Failed, None, true), "timed out"),
        (outcome(TaskStatus::Killed, None, false), "killed"),
        (outcome(TaskStatus::Killed, Some(137), false), "killed"),
    ];
    for (given, want) in cases {
        assert_eq!(given.label(), want, "{given:?}");
    }
}
