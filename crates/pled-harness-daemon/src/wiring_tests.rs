use std::path::Path;

use pled_harness_types::SessionId;

use super::{release_store, shared_store};

fn open_db_handles(path: &Path) -> Option<usize> {
    let entries = std::fs::read_dir("/proc/self/fd").ok()?;
    let target = std::fs::canonicalize(path).ok()?;
    Some(
        entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                std::fs::read_link(entry.path())
                    .ok()
                    .and_then(|link| std::fs::canonicalize(link).ok())
                    .is_some_and(|open| open == target)
            })
            .count(),
    )
}

#[tokio::test]
async fn shared_store_is_one_worker_per_database_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("shared.sqlite");
    let missing = SessionId::new("missing");

    let first = shared_store(&path).unwrap();
    let Some(opened) = open_db_handles(&path) else {
        return;
    };
    assert_eq!(opened, 1, "shared_store opened {opened} handles");

    let second = shared_store(&path).unwrap();
    assert_eq!(
        open_db_handles(&path),
        Some(opened),
        "a second worker was opened on the same file"
    );
    assert!(first.get_session(&missing).await.is_ok());
    assert!(second.get_session(&missing).await.is_ok());

    drop(first);
    drop(second);
    release_store(&path);
    let reopened = shared_store(&path).unwrap();
    assert!(
        reopened.get_session(&missing).await.is_ok(),
        "a released entry handed out a dead worker"
    );
}
