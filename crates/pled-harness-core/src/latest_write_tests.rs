use std::sync::{Arc, Mutex};

use pled_harness_types::SessionId;
use tokio::sync::Notify;

use super::LatestWrite;

type Log = Arc<Mutex<Vec<u32>>>;

fn put(slot: &LatestWrite, log: &Log, value: u32, gate: Option<Arc<Notify>>, fail: bool) {
    let log = log.clone();
    slot.put("test value", &SessionId::generate(), async move {
        if let Some(gate) = gate {
            gate.notified().await;
        }
        if fail {
            return Err(format!("disk full at {value}"));
        }
        log.lock().unwrap().push(value);
        Ok(())
    });
}

fn written(log: &Log) -> Vec<u32> {
    log.lock().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn burst_ends_with_the_last_value_in_order() {
    let slot = LatestWrite::default();
    let log = Log::default();
    for value in 1..=500 {
        put(&slot, &log, value, None, false);
        if value % 7 == 0 {
            tokio::task::yield_now().await;
        }
    }
    slot.flush().await;
    let written = written(&log);
    assert_eq!(written.last(), Some(&500));
    assert!(written.windows(2).all(|w| w[0] < w[1]), "{written:?}");
}

#[tokio::test]
async fn burst_before_the_task_runs_collapses_to_the_last_value() {
    let slot = LatestWrite::default();
    let log = Log::default();
    for value in 1..=50 {
        put(&slot, &log, value, None, false);
    }
    slot.flush().await;
    assert_eq!(written(&log), vec![50]);
}

#[tokio::test]
async fn values_put_during_a_write_collapse_into_one_follow_up() {
    let slot = LatestWrite::default();
    let log = Log::default();
    let gate = Arc::new(Notify::new());
    put(&slot, &log, 1, Some(gate.clone()), false);
    tokio::task::yield_now().await; // the task is now parked inside write 1
    for value in 2..=4 {
        put(&slot, &log, value, None, false);
    }
    gate.notify_one();
    slot.flush().await;
    assert_eq!(written(&log), vec![1, 4]);
}

#[tokio::test]
async fn failed_write_does_not_wedge_the_writer() {
    let slot = LatestWrite::default();
    let log = Log::default();
    put(&slot, &log, 1, None, true);
    slot.flush().await;
    assert!(written(&log).is_empty());
    put(&slot, &log, 2, None, false);
    slot.flush().await;
    assert_eq!(written(&log), vec![2]);
}

#[tokio::test]
async fn failed_write_does_not_drop_the_value_queued_behind_it() {
    let slot = LatestWrite::default();
    let log = Log::default();
    let gate = Arc::new(Notify::new());
    put(&slot, &log, 1, Some(gate.clone()), true);
    tokio::task::yield_now().await;
    put(&slot, &log, 2, None, false);
    gate.notify_one();
    slot.flush().await;
    assert_eq!(written(&log), vec![2]);
}

#[tokio::test]
async fn flush_on_an_idle_slot_returns_at_once() {
    LatestWrite::default().flush().await;
}
