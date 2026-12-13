use super::*;

#[test]
fn stop_message_tells_a_pending_exit_from_a_stopped_daemon() {
    assert_eq!(
        stop_message(pled_harness_client::StopOutcome::Stopped),
        "daemon stopped"
    );
    assert_eq!(
        stop_message(pled_harness_client::StopOutcome::Pending {
            work: pled_harness_types::RunningWork {
                sessions: 1,
                turns: 0,
                tasks: 0,
                monitors: 1,
            },
        }),
        "daemon will exit once idle (1 monitor running); attached clients will be \
         disconnected — use --force to stop now"
    );
}
