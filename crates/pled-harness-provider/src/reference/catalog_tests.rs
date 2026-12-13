//! The catalog's lifecycle: disk copy, TTL, background and forced fetches,
//! back-off — all driven by calls, no timer.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use futures::FutureExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

const DAY: Duration = Duration::from_secs(86_400);

fn payload(context: u32) -> String {
    format!(
        r#"{{"anthropic":{{"models":{{"claude-opus-5-5":{{"name":"Claude Opus 5.5","limit":{{"context":{context}}}}}}}}}}}"#
    )
}

/// Serves `body` with `status` to every request; counts them.
async fn server(status: u16, body: String) -> (String, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!(
        "http://{}/models.json.zstd",
        listener.local_addr().expect("addr")
    );
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            counter.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(body.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    (url, hits)
}

fn catalog_at(url: &str, path: PathBuf) -> Arc<ReferenceCatalog> {
    let catalog = Arc::new(ReferenceCatalog::default());
    catalog.enable(url, path, DAY, None).expect("enable");
    catalog
}

fn context_of(catalog: &ReferenceCatalog) -> Option<u32> {
    let index = catalog.snapshot()?;
    index.resolve("claude-opus-5-5")?.entry.context_window
}

/// Write a disk copy fetched `age` ago.
fn disk_copy(path: &Path, context: u32, age: Duration) {
    std::fs::write(path, payload(context)).expect("write");
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open");
    file.set_modified(SystemTime::now() - age).expect("mtime");
}

async fn settle(catalog: &ReferenceCatalog) {
    if let Some(notify) = catalog.in_flight() {
        // Re-checked under the notify: the fetch may end between the two.
        let notified = notify.notified_owned();
        if catalog.in_flight().is_some() {
            notified.await;
        }
    }
}

#[tokio::test]
async fn a_fresh_disk_copy_serves_without_a_fetch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("reference.json.zst");
    disk_copy(&path, 111_000, Duration::from_secs(60));
    let (url, hits) = server(200, payload(222_000)).await;
    let catalog = catalog_at(&url, path);
    catalog.ensure().await;
    assert_eq!(context_of(&catalog), Some(111_000));
    assert!(catalog.in_flight().is_none());
    assert!(catalog.load_finished().now_or_never().is_some());
    catalog.ensure().await;
    assert!(catalog.load_finished().now_or_never().is_none());
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_stale_copy_keeps_serving_while_one_fetch_replaces_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("reference.json.zst");
    disk_copy(&path, 111_000, DAY * 2);
    let (url, hits) = server(200, payload(222_000)).await;
    let catalog = catalog_at(&url, path.clone());
    catalog.ensure().await;
    // The stale copy answers at once; the fetch runs behind it.
    assert_eq!(context_of(&catalog), Some(111_000));
    assert!(catalog.load_finished().now_or_never().is_some());
    catalog.ensure().await;
    settle(&catalog).await;
    assert_eq!(context_of(&catalog), Some(222_000));
    assert!(catalog.load_finished().now_or_never().is_some());
    assert_eq!(hits.load(Ordering::SeqCst), 1, "one fetch for both calls");
    // The new copy is on disk for the next start.
    let again = catalog_at(&url, path);
    again.ensure().await;
    assert_eq!(context_of(&again), Some(222_000));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn no_copy_fetches_and_refresh_always_does() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (url, hits) = server(200, payload(333_000)).await;
    let catalog = catalog_at(&url, dir.path().join("cache").join("reference.json.zst"));
    catalog.ensure().await;
    settle(&catalog).await;
    assert_eq!(context_of(&catalog), Some(333_000));
    catalog.refresh().await;
    assert_eq!(hits.load(Ordering::SeqCst), 2, "refresh ignores the TTL");
}

#[tokio::test]
async fn a_failed_fetch_keeps_the_copy_and_backs_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("reference.json.zst");
    disk_copy(&path, 111_000, DAY * 2);
    let (url, hits) = server(500, String::new()).await;
    let catalog = catalog_at(&url, path);
    catalog.ensure().await;
    settle(&catalog).await;
    assert_eq!(context_of(&catalog), Some(111_000));
    catalog.ensure().await;
    settle(&catalog).await;
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "no retry inside RETRY_AFTER"
    );
    // The refresh key still goes out.
    catalog.refresh().await;
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_catalog_never_enabled_does_nothing() {
    let catalog = Arc::new(ReferenceCatalog::default());
    catalog.ensure().await;
    catalog.refresh().await;
    assert!(catalog.snapshot().is_none());
    assert!(catalog.in_flight().is_none());
}

#[tokio::test]
async fn a_corrupt_copy_is_refetched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("reference.json.zst");
    std::fs::write(&path, b"\x28\xb5\x2f\xfdgarbage").expect("write");
    let (url, hits) = server(200, payload(444_000)).await;
    let catalog = catalog_at(&url, path);
    catalog.ensure().await;
    settle(&catalog).await;
    assert_eq!(context_of(&catalog), Some(444_000));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
