use super::*;

#[test]
fn an_idle_store_says_so_rather_than_guessing() {
    assert_eq!(explain_store(&StoreStats::default()), "store: idle");
}

#[test]
fn a_deep_queue_is_named_as_writer_bound() {
    let mut store = StoreStats::default();
    store.exec.count = 100;
    store.exec.total_micros = 100 * 200; // 200us of work
    store.wait.count = 100;
    store.wait.total_micros = 100 * 50_000; // 50ms queued
    let text = explain_store(&store);
    assert!(text.contains("writer-bound"), "{text}");
}

#[test]
fn a_slow_commit_is_named_as_commit_not_as_durability_to_trade_away() {
    let mut store = StoreStats::default();
    store.exec.count = 100;
    store.exec.total_micros = 100 * 200; // 200us of work per call
    store.wait.count = 100;
    store.wait.total_micros = 100 * 50; // 50us queued
    // Ten commits of 100ms each, shared by a hundred calls: 10ms of commit
    // per call, which is the number that has to move.
    store.batches = 10;
    store.completed = 100;
    store.commit.count = 10;
    store.commit.total_micros = 10 * 100_000;
    let text = explain_store(&store);
    assert!(text.contains("commit-bound"), "{text}");
    assert!(
        text.contains("synchronous=NORMAL is already in force"),
        "the verdict must not offer a lever that is already pulled: {text}"
    );
}

#[test]
fn a_grouped_store_reports_what_the_batching_bought() {
    let mut store = StoreStats::default();
    store.exec.count = 128;
    store.exec.total_micros = 128 * 200;
    store.wait.count = 128;
    store.wait.total_micros = 128 * 900;
    // Two commits for 128 calls, 4ms each.
    store.batches = 2;
    store.completed = 128;
    store.commit.count = 2;
    store.commit.total_micros = 2 * 4_000;
    assert_eq!(mean_batch_size(&store), "64.0");
    assert_eq!(commit_per_call_micros(&store), 62);
    let text = explain_store(&store);
    assert!(text.contains("healthy"), "{text}");
    assert!(text.contains("batches of 64.0"), "{text}");
}

#[test]
fn a_store_with_no_commits_yet_does_not_divide_by_zero() {
    let mut store = StoreStats::default();
    store.exec.count = 1;
    store.exec.total_micros = 10;
    assert_eq!(mean_batch_size(&store), "n/a");
    assert_eq!(commit_per_call_micros(&store), 0);
}

#[test]
fn byte_counts_are_human_readable() {
    assert_eq!(human_bytes(512), "512 B");
    assert_eq!(human_bytes(2048), "2.0 KiB");
    assert_eq!(human_bytes(3 * 1024 * 1024), "3.0 MiB");
}

fn hist(count: u64, total_micros: u64) -> HistogramSnapshot {
    HistogramSnapshot {
        count,
        total_micros,
        ..HistogramSnapshot::default()
    }
}

fn launch(resolve: u64, session_open: u64, ready: u64, first: u64) -> AgentLaunchStats {
    AgentLaunchStats {
        spawns: 128,
        refused: 0,
        resolve: hist(128, 128 * resolve),
        session_open: hist(128, 128 * session_open),
        ready: hist(128, 128 * ready),
        prompt_to_first: hist(128, 128 * first),
    }
}

/// The verdict's whole job is to keep the two causes apart. Local work and
/// the model round-trip have opposite fixes, so naming the wrong one sends
/// whoever reads this down the wrong path.
#[test]
fn a_slow_model_is_not_reported_as_a_slow_spawn() {
    // A real round trip: seconds, not the milliseconds a local call takes.
    let text = explain_launch(&launch(50, 100, 200, 9_000_000));
    assert!(text.contains("provider-bound"), "{text}");
    assert!(!text.contains("local"), "{text}");
}

#[test]
fn a_slow_local_path_is_reported_as_local() {
    // A second to hand the subagent off, most of it ours, and the model
    // answers quickly — the shape that local tuning actually fixes.
    let text = explain_launch(&launch(400_000, 500_000, 1_000_000, 1_100_000));
    assert!(text.contains("local"), "{text}");
}

#[test]
fn a_fast_launch_says_so() {
    let text = explain_launch(&launch(30, 90, 150, 1_200));
    assert!(text.contains("healthy"), "{text}");
}

#[test]
fn a_daemon_that_never_spawned_is_not_reported_as_broken() {
    let idle = AgentLaunchStats::default();
    assert!(
        explain_launch(&idle).contains("idle"),
        "{}",
        explain_launch(&idle)
    );
}
