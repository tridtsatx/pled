//! `Store`: async facade over a single SQLite writer thread.
//!
//! Implementation: `std::sync::mpsc` of boxed closures `FnOnce(&mut Connection) ->
//! Result<..>` with a `tokio::sync::oneshot` for the reply; the thread opens the
//! connection (WAL, `synchronous=NORMAL`, `cache_size=-2000`, `foreign_keys=ON`),
//! runs `schema::migrate`, then loops. `Store` is `Clone` (cheap); dropping the last
//! clone stops the thread.
//!
//! One writer per database file per process: `Store::open` hands out handles to a
//! process-wide worker registry keyed by the canonical file path, so a second open
//! of the same file joins the running writer instead of opening a second
//! connection to it.
//!
//! The loop is a group commit. Whatever has already queued up is taken as one
//! batch, runs inside one transaction with a savepoint per call, and is committed
//! once — and only after that commit is anyone told "done". The commit is the only
//! step that reaches the disk, so a hundred concurrent calls pay for it once
//! instead of a hundred times. That matters because the writer is a single thread
//! and everything in the daemon queues behind it: with 128 agents writing at once,
//! one fsync per call is the difference between a store that keeps up and a daemon
//! that is serialized behind the disk.
//!
//! `synchronous=NORMAL` is the other half of it, and the reason the batching is
//! worth having. Under `FULL` every commit fsyncs, so a batch of 64 still pays a
//! full fsync and grouping buys statement round-trips only. Under `NORMAL` in WAL
//! mode the commit is a write to the WAL and the fsync is paid at the next
//! checkpoint, across every write since. The trade is deliberate: a power cut can
//! lose the tail of the transcript, and a crash of the process cannot lose a byte
//! that was reported as done.

mod agents;
mod messages;
mod metrics;
mod sessions;
mod tasks;
mod usage;

pub(crate) use metrics::StoreMetrics;

use std::any::Any;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, LazyLock, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
    mpsc as std_mpsc,
};
use std::thread::JoinHandle;
use std::time::Duration;

use rusqlite::Connection;
use tokio::sync::{mpsc, oneshot, watch};

use crate::batch::{self, Answer, Batch, Command, Execution};
use crate::capabilities::{JournalMode, StorageCapabilities, StorageDialect, SynchronousMode};
use crate::{StoreError, schema};

/// How many calls may be waiting for the writer before a send has to wait for
/// room. Two batches' worth, deliberately: a saturated queue then always has a
/// full batch waiting for the next commit, so no call waits behind a queue that
/// is being drained one commit at a time.
const QUEUE_CAPACITY: usize = 128;

/// How long a statement waits for a lock the writer does not hold — a reader on
/// another connection, or a second process with the same file open.
pub(crate) const BUSY_TIMEOUT_MS: u64 = 5_000;
const WAL_AUTOCHECKPOINT_PAGES: i64 = 1_000;
/// How long one session search may run before it is interrupted: an
/// interactive search answers well inside it, and a query that would rank a
/// huge part of the corpus gives up instead of queueing the next keystroke's.
/// It is also the reader's busy timeout, so a search answers within about
/// twice this, lock wait included.
pub const SEARCH_BUDGET: Duration = Duration::from_millis(400);
const WAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;

/// `PRAGMA synchronous` as SQLite reports it. `NORMAL` is the level the store
/// runs at, and the readback in [`Store::init_db`] is what makes sure the
/// connection is really there rather than merely asked to be.
const SQLITE_SYNCHRONOUS_NORMAL: i64 = 1;

struct Inner {
    sender: mpsc::Sender<Command>,
    closing: AtomicBool,
    joined: watch::Receiver<bool>,
    joined_tx: watch::Sender<bool>,
    handle: Mutex<Option<JoinHandle<()>>>,
    shared_key: Option<PathBuf>,
    fault: AtomicBool,
    metrics: Arc<StoreMetrics>,
    /// The read-only connection of a file store; an in-memory store has no
    /// second connection to see its data, so its searches run on the writer.
    reader: Option<Arc<crate::reader::Reader>>,
}

/// Write a consistent standalone SQLite snapshot of `db_path` to `dest` via `VACUUM INTO`,
/// writing to a sibling temp file first and atomically renaming it into place.
pub fn backup_sqlite_to(db_path: &Path, dest: &Path) -> Result<(), StoreError> {
    use rusqlite::OpenFlags;
    let tmp = dest.with_file_name(format!(
        "{}.tmp",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("pled.db.backup")
    ));
    let _ = std::fs::remove_file(&tmp);
    let tmp_str = tmp
        .to_str()
        .ok_or_else(|| StoreError::Invalid("backup path is not valid UTF-8".into()))?;
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
    if let Err(err) = conn.execute("VACUUM INTO ?1", [tmp_str]) {
        let _ = std::fs::remove_file(&tmp);
        return Err(StoreError::Sqlite(err));
    }
    if let Err(err) = std::fs::rename(&tmp, dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(StoreError::Io(err));
    }
    Ok(())
}

fn shared_workers() -> &'static Mutex<HashMap<PathBuf, Weak<Inner>>> {
    static WORKERS: LazyLock<Mutex<HashMap<PathBuf, Weak<Inner>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    &WORKERS
}

fn worker_key(path: &Path) -> PathBuf {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path.file_name().unwrap_or(path.as_os_str());
    match std::fs::canonicalize(parent) {
        Ok(parent) => parent.join(name),
        Err(_) => path.to_path_buf(),
    }
}

fn reuse_worker(key: &Path) -> Option<Arc<Inner>> {
    let mut workers = shared_workers()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let inner = workers.get(key).and_then(Weak::upgrade)?;
    if inner.closing.load(Ordering::Acquire) {
        return None;
    }
    workers.retain(|_, weak| weak.strong_count() > 0);
    Some(inner)
}

fn register_worker(key: &Path, inner: &Arc<Inner>) {
    shared_workers()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(key.to_path_buf(), Arc::downgrade(inner));
}

fn unregister_worker(key: &Path, inner: &Arc<Inner>) {
    let mut workers = shared_workers()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let ours = workers
        .get(key)
        .and_then(Weak::upgrade)
        .is_some_and(|current| Arc::ptr_eq(&current, inner));
    if ours {
        workers.remove(key);
    }
}

fn journal_mode_from_str(value: &str) -> JournalMode {
    match value.trim() {
        "delete" => JournalMode::Delete,
        "truncate" => JournalMode::Truncate,
        "persist" => JournalMode::Persist,
        "memory" => JournalMode::Memory,
        "wal" => JournalMode::Wal,
        _ => JournalMode::Other,
    }
}

fn synchronous_from_i64(value: i64) -> SynchronousMode {
    match value {
        0 => SynchronousMode::Off,
        1 => SynchronousMode::Normal,
        2 => SynchronousMode::Full,
        3 => SynchronousMode::Extra,
        _ => SynchronousMode::Other,
    }
}

#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

impl Inner {
    fn reap(&self) {
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        let Some(handle) = handle else {
            return;
        };

        let joined_tx = self.joined_tx.clone();
        let reaper = std::thread::Builder::new()
            .name("pled-store-reaper".to_string())
            .spawn(move || {
                let _ = handle.join();
                let _ = joined_tx.send(true);
            });
        if reaper.is_err() {
            let _ = self.joined_tx.send(true);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let handle = self.handle.get_mut().ok().and_then(|handle| handle.take());
        let Some(handle) = handle else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("pled-store-reaper".to_string())
            .spawn(move || {
                let _ = handle.join();
            });
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let is_memory = path.to_str() == Some(":memory:");
        Self::start_worker(path.to_path_buf(), is_memory)
    }

    pub fn open_in_memory() -> Result<Store, StoreError> {
        Self::start_worker(PathBuf::from(":memory:"), true)
    }

    #[cfg(debug_assertions)]
    pub fn set_fault_injection(&self, enabled: bool) {
        self.inner.fault.store(enabled, Ordering::Release);
    }

    fn start_worker(path: PathBuf, is_memory: bool) -> Result<Store, StoreError> {
        let shared_key = (!is_memory).then(|| worker_key(&path));
        if let Some(key) = shared_key.as_deref()
            && let Some(inner) = reuse_worker(key)
        {
            return Ok(Store { inner });
        }

        let (init_tx, init_rx) = std_mpsc::sync_channel::<Result<(), StoreError>>(1);
        let (tx, rx) = mpsc::channel::<Command>(QUEUE_CAPACITY);
        let (joined_tx, joined_rx) = watch::channel(false);

        let inner = Arc::new(Inner {
            sender: tx,
            closing: AtomicBool::new(false),
            joined: joined_rx,
            joined_tx,
            handle: Mutex::new(None),
            shared_key: shared_key.clone(),
            fault: AtomicBool::new(false),
            metrics: Arc::new(StoreMetrics::default()),
            reader: (!is_memory)
                .then(|| Arc::new(crate::reader::Reader::new(path.clone(), SEARCH_BUDGET))),
        });

        let worker_inner = Arc::downgrade(&inner);
        // A handle on the instrumentation, not on `Inner`: holding `Inner` here
        // would keep the sender — and so this very thread — alive for as long as
        // the writer runs.
        let worker_metrics = Arc::clone(&inner.metrics);
        let builder = std::thread::Builder::new().name("pled-store".to_string());
        let handle = builder
            .spawn(move || {
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    Self::run_worker(path, is_memory, worker_inner, init_tx, rx, worker_metrics);
                }));
            })
            .map_err(StoreError::Io)?;

        *inner
            .handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
        if let Some(key) = shared_key.as_deref() {
            register_worker(key, &inner);
        }

        init_rx.recv().map_err(|_| StoreError::Closed)??;

        Ok(Store { inner })
    }

    fn run_worker(
        path: PathBuf,
        is_memory: bool,
        inner: Weak<Inner>,
        init_tx: std_mpsc::SyncSender<Result<(), StoreError>>,
        mut rx: mpsc::Receiver<Command>,
        metrics: Arc<StoreMetrics>,
    ) {
        let conn_res = if is_memory {
            Connection::open_in_memory()
        } else {
            Connection::open(&path)
        };

        let mut conn = match conn_res {
            Ok(conn) => conn,
            Err(error) => {
                let _ = init_tx.send(Err(StoreError::Sqlite(error)));
                return;
            }
        };

        if let Err(error) = Self::init_db(&mut conn, is_memory) {
            let _ = init_tx.send(Err(error));
            return;
        }

        if init_tx.send(Ok(())).is_err() {
            return;
        }

        while let Some(first) = rx.blocking_recv() {
            let Batch {
                executions,
                close_after,
            } = batch::collect_batch(&mut rx, first);
            batch::run_batch(&mut conn, executions, is_memory, &metrics);
            if close_after {
                rx.close();
                break;
            }
        }

        Self::finish_db(&mut conn, is_memory);

        if let Some(inner) = inner.upgrade()
            && let Some(key) = inner.shared_key.clone()
        {
            unregister_worker(&key, &inner);
        }
    }

    fn init_db(conn: &mut Connection, is_memory: bool) -> Result<(), StoreError> {
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        if !is_memory {
            let mode: String =
                conn.query_row("PRAGMA journal_mode = WAL;", [], |row| row.get(0))?;
            if !mode.trim().eq_ignore_ascii_case("wal") {
                return Err(StoreError::Invalid(format!(
                    "sqlite refused WAL journaling: journal_mode = {mode}"
                )));
            }
        }
        conn.execute_batch(&format!(
            r#"
            PRAGMA synchronous = NORMAL;
            PRAGMA cache_size = -2000;
            PRAGMA foreign_keys = ON;
            PRAGMA wal_autocheckpoint = {WAL_AUTOCHECKPOINT_PAGES};
            PRAGMA journal_size_limit = {WAL_SIZE_LIMIT_BYTES};
            "#,
        ))?;
        // Read back rather than trust the pragma: a build of SQLite that refused
        // it would otherwise silently run the store at the durability level the
        // pragma asked for before this line, with nothing reporting the gap.
        let synchronous: i64 = conn.query_row("PRAGMA synchronous;", [], |row| row.get(0))?;
        if !is_memory && synchronous != SQLITE_SYNCHRONOUS_NORMAL {
            return Err(StoreError::Invalid(format!(
                "sqlite refused synchronous = NORMAL: synchronous = {synchronous}"
            )));
        }
        schema::migrate(conn)?;
        Ok(())
    }

    /// What the open connection actually offers, read back from the live pragmas.
    /// A file store is expected to satisfy [`DialectRequirements::PLED`];
    /// [`Store::open_in_memory`] cannot offer WAL and reports the gap instead of
    /// pretending otherwise.
    ///
    /// [`DialectRequirements::PLED`]: crate::capabilities::DialectRequirements::PLED
    pub async fn storage_capabilities(&self) -> Result<StorageCapabilities, StoreError> {
        self.call(|conn| {
            let journal_mode: String =
                conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
            let synchronous: i64 = conn.query_row("PRAGMA synchronous;", [], |row| row.get(0))?;
            let fts5 = conn
                .query_row(
                    "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'pled_fts5_probe';",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .is_ok();
            Ok(StorageCapabilities {
                dialect: StorageDialect::Sqlite,
                fts5,
                journal_mode: journal_mode_from_str(&journal_mode),
                synchronous: synchronous_from_i64(synchronous),
                transactions: true,
                keyset_pagination: true,
            })
        })
        .await
    }

    /// The future this hands back owns a clone of the writer's handle and the
    /// call itself — the precise-capture list says so, which is what lets a
    /// caller queue a call, drop its `Store`, and still get an answer.
    pub(crate) fn call<T: Send + 'static, F>(
        &self,
        f: F,
    ) -> impl std::future::Future<Output = Result<T, StoreError>> + use<T, F>
    where
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let inner = self.inner.clone();
        async move {
            if inner.closing.load(Ordering::Acquire) {
                return Err(StoreError::Closed);
            }
            if inner.fault.load(Ordering::Acquire) {
                return Err(StoreError::Invalid("injected store failure".into()));
            }

            let (tx, rx) = oneshot::channel::<Answer>();
            let command = Command::Execute(Execution {
                // Stamped here, read inside the writer: the gap between the two
                // is exactly the time this caller spent queued behind others.
                enqueued_at: std::time::Instant::now(),
                task: Box::new(move |conn| Ok(Box::new(f(conn)?) as Box<dyn Any + Send>)),
                reply: tx,
            });

            inner.metrics.enqueued();
            if inner.sender.send(command).await.is_err() {
                inner.metrics.dequeued();
                inner.metrics.refused.fetch_add(1, Ordering::Relaxed);
                return Err(StoreError::Closed);
            }
            let value = rx.await.map_err(|_| StoreError::Closed)??;
            Ok(*value.downcast::<T>().map_err(|_| {
                StoreError::Invalid("store writer returned another call's answer".to_string())
            })?)
        }
    }

    fn finish_db(conn: &mut Connection, is_memory: bool) {
        if is_memory {
            return;
        }
        batch::rollback_if_needed(conn);
        if !batch::checkpoint_wal(conn, true) {
            batch::checkpoint_wal(conn, false);
        }
    }

    /// Flush and stop the writer thread. A store shared with other handles keeps
    /// its writer alive; the last handle to close stops it.
    pub async fn close(self) {
        if Arc::strong_count(&self.inner) > 1 {
            return;
        }
        let first_close = !self.inner.closing.swap(true, Ordering::AcqRel);
        self.inner.reap();

        if first_close {
            let sender = self.inner.sender.clone();
            let close_thread = std::thread::Builder::new()
                .name("pled-store-close".to_string())
                .spawn(move || {
                    let _ = catch_unwind(AssertUnwindSafe(|| {
                        let _ = sender.blocking_send(Command::Close);
                    }));
                });
            if close_thread.is_err() {
                let _ = self.inner.sender.send(Command::Close).await;
            }
        }

        let mut joined = self.inner.joined.clone();
        loop {
            if *joined.borrow_and_update() {
                break;
            }
            if joined.changed().await.is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod worker_tests;
