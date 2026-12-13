use std::time::{Duration, Instant};

use pled_harness_types::{ProgressSource, TaskProgress};
// The tasks below run POSIX shell commands: Unix only (Windows runs them in
// the `pled shell-worker`, which a test binary of this crate cannot start).
#[cfg(unix)]
use pled_harness_types::{AgentId, ExecConfig, SessionId};
#[cfg(unix)]
use tokio::sync::broadcast::error::RecvError;

#[cfg(unix)]
use super::OUTPUT_EMIT_INTERVAL;
use super::{OutputCoalescer, ProgressThrottle, apply_measured};
#[cfg(unix)]
use crate::manager::{TaskEvent, TaskManager};
#[cfg(unix)]
use crate::spec::TaskSpec;

#[test]
fn throttle_emits_first_then_holds_inside_window() {
    let base = Instant::now();
    let mut t = ProgressThrottle::new(Duration::from_millis(500));
    assert!(t.on_progress(base));
    assert!(!t.on_progress(base + Duration::from_millis(10)));
    assert!(!t.on_progress(base + Duration::from_millis(499)));
    assert!(t.on_progress(base + Duration::from_millis(500)));
}

#[test]
fn throttle_owes_one_trailing_emit_then_stops() {
    let base = Instant::now();
    let mut t = ProgressThrottle::new(Duration::from_millis(500));
    assert!(t.on_progress(base));
    assert!(t.flush_deadline().is_none());
    assert!(!t.on_progress(base + Duration::from_millis(100)));
    assert!(!t.on_progress(base + Duration::from_millis(200)));
    assert_eq!(t.flush_deadline(), Some(base + Duration::from_millis(500)));
    assert!(t.on_flush(base + Duration::from_millis(500)));
    assert!(t.flush_deadline().is_none());
    assert!(!t.on_flush(base + Duration::from_millis(600)));
}

#[test]
fn throttle_caps_a_burst_to_three_per_second() {
    let base = Instant::now();
    let mut t = ProgressThrottle::new(Duration::from_millis(500));
    let mut emitted = 0;
    // 1000 progress values spread over one second (1 ms apart).
    for i in 0..1000u64 {
        if t.on_progress(base + Duration::from_millis(i)) {
            emitted += 1;
        }
    }
    assert!(emitted <= 3, "emitted {emitted}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn noisy_task_progress_is_coalesced() {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(tmp.path().to_path_buf(), ExecConfig::default());
    let mut rx = mgr.subscribe();
    let spec = TaskSpec::new(
        SessionId::generate(),
        AgentId::generate(),
        "yes '1/100000' | head -n 100000",
        std::env::current_dir().unwrap(),
    );
    let info = mgr.spawn(spec).await.unwrap();
    let started = Instant::now();
    let mut progress = 0usize;
    loop {
        match tokio::time::timeout(Duration::from_secs(20), rx.recv()).await {
            Ok(Ok(TaskEvent::Progress(p))) if p.id == info.id => progress += 1,
            Ok(Ok(TaskEvent::Ended(e))) if e.id == info.id => break,
            Ok(Ok(_)) | Ok(Err(RecvError::Lagged(_))) => {}
            Ok(Err(RecvError::Closed)) => panic!("event channel closed"),
            Err(_) => panic!("task did not end in time"),
        }
    }
    let secs = started.elapsed().as_secs_f64();
    assert!(
        (progress as f64) <= secs * 3.0 + 2.0,
        "{progress} Progress events in {secs:.2}s"
    );
}

#[test]
fn output_first_batch_goes_out_then_text_is_held_and_flushed() {
    let base = Instant::now();
    let mut c = OutputCoalescer::new(Duration::from_millis(200), 1024);
    assert_eq!(c.push("a\n", base).as_deref(), Some("a\n"));
    assert!(c.flush_deadline().is_none());
    assert_eq!(c.push("b\n", base + Duration::from_millis(10)), None);
    assert_eq!(c.push("c\n", base + Duration::from_millis(20)), None);
    assert_eq!(c.flush_deadline(), Some(base + Duration::from_millis(200)));
    assert_eq!(
        c.on_flush(base + Duration::from_millis(200)).as_deref(),
        Some("b\nc\n")
    );
    assert!(c.flush_deadline().is_none());
    assert_eq!(c.on_flush(base + Duration::from_millis(400)), None);
    assert_eq!(c.take_rest(), None);
}

#[test]
fn output_over_the_size_cap_goes_out_at_once() {
    let base = Instant::now();
    let mut c = OutputCoalescer::new(Duration::from_millis(200), 8);
    assert!(c.push("1\n", base).is_some());
    assert_eq!(c.push("2345\n", base + Duration::from_millis(1)), None);
    assert_eq!(
        c.push("6789\n", base + Duration::from_millis(2)).as_deref(),
        Some("2345\n6789\n")
    );
    assert!(c.flush_deadline().is_none());
}

#[test]
fn held_output_is_handed_over_at_the_end() {
    let base = Instant::now();
    let mut c = OutputCoalescer::new(Duration::from_millis(200), 1024);
    assert!(c.push("x\n", base).is_some());
    assert_eq!(c.push("y\n", base + Duration::from_millis(5)), None);
    assert_eq!(c.take_rest().as_deref(), Some("y\n"));
    assert_eq!(c.take_rest(), None);
    assert!(c.flush_deadline().is_none());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn noisy_task_output_is_coalesced_and_complete_before_ended() {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(tmp.path().to_path_buf(), ExecConfig::default());
    let mut rx = mgr.subscribe();
    // Many small writes, spread over about a second.
    let spec = TaskSpec::new(
        SessionId::generate(),
        AgentId::generate(),
        "i=0; while [ $i -lt 200 ]; do echo line$i; i=$((i+1)); sleep 0.005; done",
        std::env::current_dir().unwrap(),
    );
    let info = mgr.spawn(spec).await.unwrap();
    let started = Instant::now();
    let mut events = 0usize;
    let mut text = String::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(20), rx.recv()).await {
            Ok(Ok(TaskEvent::Output {
                info: i, text: t, ..
            })) if i.id == info.id => {
                events += 1;
                text.push_str(&t);
            }
            Ok(Ok(TaskEvent::Ended(e))) if e.id == info.id => break,
            Ok(Ok(_)) => {}
            Ok(Err(RecvError::Lagged(n))) => panic!("lagged by {n}"),
            Ok(Err(RecvError::Closed)) => panic!("event channel closed"),
            Err(_) => panic!("task did not end in time"),
        }
    }
    let secs = started.elapsed().as_secs_f64();
    let expected: String = (0..200).map(|i| format!("line{i}\n")).collect();
    assert_eq!(text, expected, "every line arrives, in order, before Ended");
    assert!(
        (events as f64) <= secs / OUTPUT_EMIT_INTERVAL.as_secs_f64() + 3.0,
        "{events} Output events in {secs:.2}s"
    );
}

/// A known secret is gone from everything the task's output reaches — the live
/// `Output` events, the spool, the buffer's tail and head+tail — even when the
/// process writes it in two pieces that arrive as separate reads.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_known_secret_never_reaches_spool_buffer_or_live_output() {
    const KEY: &str = "sk-test-0123456789abcdef";
    const LABEL: &str = "[redacted: bubna api key]";
    let tmp = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(tmp.path().to_path_buf(), ExecConfig::default());
    mgr.redactor().set(crate::redact::SecretSet::new([(
        "bubna api key".to_string(),
        KEY.to_string(),
    )]));
    let mut rx = mgr.subscribe();
    let second_half = tmp.path().join("hold-second-half");
    let stderr = tmp.path().join("hold-stderr");
    std::fs::write(&second_half, b"").unwrap();
    std::fs::write(&stderr, b"").unwrap();
    let spec = TaskSpec::new(
        SessionId::generate(),
        AgentId::generate(),
        "printf 'api_key = \"sk-test-0123'; \
         while [ -f hold-second-half ]; do sleep 0.01; done; printf '456789abcdef\"\\n'; \
         while [ -f hold-stderr ]; do sleep 0.01; done; printf 'err sk-test-0123456789abcdef' >&2",
        tmp.path(),
    );
    let info = mgr.spawn(spec).await.unwrap();
    // The non-secret prefix reached the buffer: the first pipe read has happened.
    tokio::time::timeout(Duration::from_secs(10), async {
        while mgr.info(&info.id).unwrap().output_bytes == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("first stdout chunk was not read");
    std::fs::remove_file(second_half).unwrap();
    let mut live = String::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(20), rx.recv()).await {
            Ok(Ok(TaskEvent::Output { info: i, text, .. })) if i.id == info.id => {
                // Both pipes share one spool; keep stderr after the complete stdout line.
                if live.is_empty() {
                    std::fs::remove_file(&stderr).unwrap();
                }
                live.push_str(&text);
            }
            Ok(Ok(TaskEvent::Ended(e))) if e.id == info.id => break,
            Ok(Ok(_)) => {}
            Ok(Err(error)) => panic!("event channel: {error}"),
            Err(_) => panic!("task did not end in time"),
        }
    }
    let spool = tokio::fs::read_to_string(&info.output_path).await.unwrap();
    let tail = mgr.tail(&info.id, 10).await.unwrap().join("\n");
    let output = mgr.output(&info.id, 10_000).await.unwrap();
    for (what, text) in [
        ("live", &live),
        ("spool", &spool),
        ("tail", &tail),
        ("output", &output),
    ] {
        assert!(!text.contains(KEY), "{what} leaks the key: {text:?}");
        assert!(
            text.contains(&format!("api_key = \"{LABEL}\"")),
            "{what}: {text:?}"
        );
    }
    assert!(spool.contains(&format!("err {LABEL}")), "{spool:?}");
}

fn progress(source: ProgressSource, message: &str) -> TaskProgress {
    TaskProgress {
        current: None,
        total: None,
        percent: None,
        message: Some(message.to_owned()),
        source,
        updated_at_ms: 1,
    }
}

#[test]
fn a_measured_rate_never_replaces_another_source() {
    for source in [ProgressSource::Parsed, ProgressSource::Reported] {
        let mut current = Some(progress(source, "Compiling x"));
        assert!(!apply_measured(&mut current, Some("≈ 5 MB/s".into()), 2));
        assert!(!apply_measured(&mut current, None, 2));
        assert_eq!(current, Some(progress(source, "Compiling x")));
    }
}

#[test]
fn a_measured_rate_appears_updates_and_fades() {
    let mut current = None;
    assert!(apply_measured(&mut current, Some("≈ 5 MB/s".into()), 2));
    let shown = current.clone().expect("shown");
    assert_eq!(shown.source, ProgressSource::Measured);
    assert_eq!(shown.message.as_deref(), Some("≈ 5 MB/s"));
    // The same text is no change (no event, no redraw).
    assert!(!apply_measured(&mut current, Some("≈ 5 MB/s".into()), 3));
    assert_eq!(current.as_ref().map(|p| p.updated_at_ms), Some(2));
    assert!(apply_measured(&mut current, Some("≈ 7 MB/s".into()), 4));
    assert!(apply_measured(&mut current, None, 5));
    assert_eq!(current, None);
    assert!(!apply_measured(&mut current, None, 6));
}

/// A task that prints nothing but burns CPU is not stalled; one that sleeps is.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_busy_task_is_not_stalled_and_an_idle_one_is() {
    let tmp = tempfile::tempdir().unwrap();
    let config = ExecConfig {
        stall_secs: 1,
        ..Default::default()
    };
    let mgr = TaskManager::new(tmp.path().to_path_buf(), config);
    let mut rx = mgr.subscribe();
    let spawn = |script: &str| {
        TaskSpec::new(
            SessionId::generate(),
            AgentId::generate(),
            script,
            std::env::current_dir().unwrap(),
        )
    };
    let busy = mgr.spawn(spawn("while :; do :; done")).await.unwrap();
    let idle = mgr.spawn(spawn("sleep 30")).await.unwrap();

    let mut stalled = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_millis(3500);
    while let Ok(event) = tokio::time::timeout_at(until, rx.recv()).await {
        if let Ok(TaskEvent::Stalled(info)) = event {
            stalled.push(info.id);
        }
    }
    let _ = mgr.kill(&busy.id).await;
    let _ = mgr.kill(&idle.id).await;
    assert!(stalled.contains(&idle.id), "idle task never stalled");
    assert!(!stalled.contains(&busy.id), "busy task was called stalled");
}

/// A task that only moves bytes shows the rate as its progress, and the rate
/// is gone once it ends.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn bytes_moved_become_progress_until_the_task_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let config = ExecConfig {
        stall_secs: 1,
        ..Default::default()
    };
    let mgr = TaskManager::new(tmp.path().to_path_buf(), config);
    let mut rx = mgr.subscribe();
    let spec = TaskSpec::new(
        SessionId::generate(),
        AgentId::generate(),
        "dd if=/dev/zero of=/dev/null bs=1M count=100000000 2>/dev/null",
        std::env::current_dir().unwrap(),
    );
    let info = mgr.spawn(spec).await.unwrap();
    let mut measured = None;
    let mut ended = None;
    let until = tokio::time::Instant::now() + Duration::from_secs(30);
    while let Ok(Ok(event)) = tokio::time::timeout_at(until, rx.recv()).await {
        match event {
            TaskEvent::Progress(i) if i.id == info.id && measured.is_none() => {
                measured = i.progress;
                mgr.kill(&info.id).await.unwrap();
            }
            TaskEvent::Ended(i) if i.id == info.id => {
                ended = Some(i);
                break;
            }
            _ => {}
        }
    }
    let progress = measured.expect("a measured rate within the first ticks");
    assert_eq!(progress.source, ProgressSource::Measured);
    assert!(progress.message.is_some_and(|m| m.starts_with("≈ ")));
    assert_eq!(ended.expect("ended").progress, None);
}
