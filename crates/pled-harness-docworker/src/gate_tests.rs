use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use super::Gate;

#[test]
fn never_more_holders_than_permits() {
    static GATE: Gate = Gate::new(2);
    static NOW: AtomicUsize = AtomicUsize::new(0);
    static PEAK: AtomicUsize = AtomicUsize::new(0);

    let threads: Vec<_> = (0..8)
        .map(|_| {
            thread::spawn(|| {
                let permit = GATE
                    .acquire(Duration::from_secs(10))
                    .expect("a slot in time");
                let now = NOW.fetch_add(1, Ordering::SeqCst) + 1;
                PEAK.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(20));
                NOW.fetch_sub(1, Ordering::SeqCst);
                drop(permit);
            })
        })
        .collect();
    for t in threads {
        t.join().expect("thread");
    }
    assert_eq!(
        PEAK.load(Ordering::SeqCst),
        2,
        "both slots used, never a third"
    );
}

#[test]
fn a_full_gate_gives_up_after_the_wait_and_a_freed_slot_is_reusable() {
    let gate = Gate::new(1);
    let held = gate.acquire(Duration::from_millis(10)).expect("first");
    assert!(gate.acquire(Duration::from_millis(30)).is_none());
    drop(held);
    assert!(gate.acquire(Duration::from_millis(10)).is_some());
}
