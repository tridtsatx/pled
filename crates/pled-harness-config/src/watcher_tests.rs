use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::event::{AccessKind, AccessMode, ModifyKind};
use notify::{Event, EventKind};
use tempfile::tempdir;

use super::*;

async fn next_change<T>(rx: &mut tokio::sync::mpsc::Receiver<T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), rx.recv())
        .await
        .expect("watcher did not report the file change")
        .expect("watcher closed before reporting the file change")
}

#[tokio::test(start_paused = true)]
async fn test_debounce_multiple_rapid_events_triggers_single_reload() {
    let (tx, rx) = tokio::sync::mpsc::channel::<String>(100);
    let reload_count = Arc::new(AtomicUsize::new(0));
    let count_clone = Arc::clone(&reload_count);

    let handle = tokio::spawn(async move {
        run_debounced(
            rx,
            Duration::from_millis(50),
            |s| s == "config.toml",
            move || {
                count_clone.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await;
    });

    // Send 5 rapid events within 20ms
    for _ in 0..5 {
        tx.send("config.toml".to_string()).await.unwrap();
        tokio::time::advance(Duration::from_millis(4)).await;
    }

    // Past the first deadline but still within 50 ms of the last write.
    tokio::time::advance(Duration::from_millis(35)).await;
    tokio::task::yield_now().await;
    assert_eq!(reload_count.load(Ordering::SeqCst), 0);
    tokio::time::advance(Duration::from_millis(50)).await;
    tokio::task::yield_now().await;

    assert_eq!(
        reload_count.load(Ordering::SeqCst),
        1,
        "rapid writes should debounce to exactly 1 reload"
    );

    drop(tx);
    handle.await.unwrap();
}

#[tokio::test]
async fn test_is_relevant_event_filtering() {
    let target = std::ffi::OsStr::new("config.toml");

    let event_match = Event {
        kind: EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)),
        paths: vec![PathBuf::from("/some/path/config.toml")],
        attrs: Default::default(),
    };
    assert!(is_relevant_event(&event_match, target));

    let event_other_file = Event {
        kind: EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)),
        paths: vec![PathBuf::from("/some/path/other.toml")],
        attrs: Default::default(),
    };
    assert!(!is_relevant_event(&event_other_file, target));

    let event_access = Event {
        kind: EventKind::Access(AccessKind::Open(AccessMode::Read)),
        paths: vec![PathBuf::from("/some/path/config.toml")],
        attrs: Default::default(),
    };
    assert!(!is_relevant_event(&event_access, target));
}

#[tokio::test]
async fn test_rewritten_file_reloads_once_for_multiple_touches() {
    let dir = tempdir().unwrap();
    let config_file = dir.path().join("config.toml");
    std::fs::write(&config_file, "provider.default = 'model-a'\n").unwrap();

    let (tx, mut reloads) = tokio::sync::mpsc::channel(2);

    let watcher = ConfigWatcher::watch(
        config_file.clone(),
        Duration::from_millis(100),
        move |res| {
            tx.try_send(res).unwrap();
        },
    )
    .unwrap();

    // Rapidly write to the file multiple times (simulating editor chunk writes)
    for i in 0..4 {
        std::fs::write(
            &config_file,
            format!("provider.default = 'model-batch-{i}'\n"),
        )
        .unwrap();
    }

    let config = next_change(&mut reloads).await.unwrap();
    assert_eq!(config.provider.default.as_deref(), Some("model-batch-3"));
    assert!(
        tokio::time::timeout(Duration::from_millis(250), reloads.recv())
            .await
            .is_err(),
        "multiple rapid touches should reload once"
    );

    drop(watcher);
}

#[tokio::test]
async fn test_rename_in_place_picked_up() {
    let dir = tempdir().unwrap();
    let config_file = dir.path().join("config.toml");
    let temp_file = dir.path().join("config.toml.tmp");

    std::fs::write(&config_file, "provider.default = 'old-model'\n").unwrap();

    let (tx, mut reloads) = tokio::sync::mpsc::channel(2);

    let watcher =
        ConfigWatcher::watch(config_file.clone(), Duration::from_millis(50), move |res| {
            tx.try_send(res).unwrap();
        })
        .unwrap();

    // Simulate atomic save: write to temp file, then rename in place over target
    std::fs::write(&temp_file, "provider.default = 'renamed-model'\n").unwrap();
    std::fs::rename(&temp_file, &config_file).unwrap();

    let config = next_change(&mut reloads).await.unwrap();
    assert_eq!(
        config.provider.default.as_deref(),
        Some("renamed-model"),
        "atomic rename-in-place must be detected by watcher"
    );

    drop(watcher);
}

#[tokio::test]
async fn test_unparseable_file_leaves_previous_config_in_force_and_surfaces_error() {
    let dir = tempdir().unwrap();
    let config_file = dir.path().join("config.toml");
    std::fs::write(&config_file, "provider.default = 'good-model'\n").unwrap();

    // Running config held in daemon / client
    let active_config = Arc::new(Mutex::new(
        crate::load_from_path(&config_file).expect("initial load should succeed"),
    ));
    let active_clone = Arc::clone(&active_config);

    let (tx, mut errors) = tokio::sync::mpsc::channel(1);

    let watcher = ConfigWatcher::watch(
        config_file.clone(),
        Duration::from_millis(50),
        move |res| match res {
            Ok(new_cfg) => {
                *active_clone.lock().unwrap() = new_cfg;
            }
            Err(e) => {
                let _ = tx.try_send(e.to_string());
            }
        },
    )
    .unwrap();

    // Write corrupted unparseable TOML
    std::fs::write(&config_file, "[[[invalid unclosed toml syntax :::").unwrap();

    let err = next_change(&mut errors).await;
    assert!(
        err.contains("invalid config"),
        "error message should detail config failure"
    );

    // Active config must NOT be wiped or corrupted; remains previous config
    assert_eq!(
        active_config.lock().unwrap().provider.default.as_deref(),
        Some("good-model"),
        "previous valid config must remain in force when parse fails"
    );

    drop(watcher);
}

#[test]
fn test_extension_filter_ignores_reads_and_other_files() {
    let modified = |name: &str| Event {
        kind: EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)),
        paths: vec![std::path::PathBuf::from(name)],
        attrs: Default::default(),
    };
    assert!(is_relevant_for_extension(&modified("/t/a.toml"), "toml"));
    assert!(!is_relevant_for_extension(
        &modified("/t/a.toml.tmp"),
        "toml"
    ));
    assert!(!is_relevant_for_extension(&modified("/t/a"), "toml"));
    let read = Event {
        kind: EventKind::Access(AccessKind::Close(AccessMode::Read)),
        paths: vec![std::path::PathBuf::from("/t/a.toml")],
        attrs: Default::default(),
    };
    assert!(!is_relevant_for_extension(&read, "toml"));
}

#[test]
fn test_dir_watcher_reports_a_new_file_and_stops_when_dropped() {
    let temp = tempdir().expect("tempdir");
    let dir = temp.path().join("themes");
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let watcher = DirWatcher::watch(&dir, "toml", move || {
        let _ = tx.send(());
    })
    .expect("watch creates the directory");
    assert!(dir.is_dir());

    std::fs::write(dir.join("a.toml"), "x").expect("write");
    rx.recv_timeout(Duration::from_secs(10))
        .expect("a *.toml write is reported");

    drop(watcher);
    // The sender lived in the callback: once the watcher is gone (queued events drained) the
    // channel disconnects.
    loop {
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(()) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                panic!("the watcher kept running after being dropped")
            }
        }
    }
}
