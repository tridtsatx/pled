//! The write phase of `write`, `edit` and `multi_edit`, safe against an
//! interrupted turn.
//!
//! The turn drops a tool's future when the user interrupts (`call_bounded` in
//! the core). Dropped in the middle of its writes, a call would leave some files
//! written and others not, the ledger unaware of what landed, a
//! `.name.pled-tmp-*` beside the file, and the model told "cancelled" about
//! files that did change. So once the user has allowed a change, its files are
//! written by a task of its own that always runs to the end and keeps the call's
//! locks until the ledger has recorded what landed. A batch keeps its
//! all-or-nothing contract: a failed write puts back the files already written.
//!
//! The call waits for the task's result. If the call is gone by then, exactly
//! one side reports what happened through [`ToolHost::report_landed`] (the agent
//! reads it at its next step): the call's dropped receiver reports a result that
//! had already arrived; a result sent after that bounces back to the task, which
//! reports it.
//!
//! Shutdown: a runtime that stops drops its tasks at their next await, which
//! would cut a batch in half after all. The core's shutdown therefore waits for
//! the write phases in flight ([`settle_writes`], bounded) before it lets the
//! runtime go; one still running past the bound is logged and may be cut.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use pled_harness_types::AgentId;
use tokio::sync::{Notify, oneshot};

use super::helpers::{canonicalize_best_effort, write_atomic};
use crate::host::ToolHost;
use crate::registry::PathWriteGuard;
use crate::{ToolCtx, ToolError, WriteLock};

/// Characters of a landed report (the call's result is quoted in it).
const REPORT_CHARS: usize = 2_000;

/// One file of a write phase.
pub(crate) struct FileWrite {
    /// As the call resolved it; the write goes through a symlink to its target.
    pub full_path: PathBuf,
    /// As the model knows it.
    pub rel: String,
    /// What a rollback puts back when a later file of the batch fails; `None`:
    /// the file did not exist, so a rollback removes it.
    pub original: Option<String>,
    pub new: String,
    /// Create missing parent directories first (`write` of a new file).
    pub create_parent: bool,
}

/// The locks a call took for its read-check-write ([`lock`]). The write task
/// releases them once the ledger has recorded what landed, so no other writer
/// reads a file between its write and that record.
pub(crate) struct Held {
    _ledger: WriteLock,
    _paths: Vec<PathWriteGuard>,
}

/// Lock `paths` for a read-check-write: the ledger lock over all of them, then
/// each path's write lock in canonical-path order — always in that order, so
/// two multi-file calls cannot deadlock. A cancel while waiting is `Cancelled`.
pub(crate) async fn lock(ctx: &ToolCtx, paths: &[PathBuf]) -> Result<Held, ToolError> {
    let ledger = ctx.host.ledger_lock(paths).await;
    let mut order: Vec<PathBuf> = paths.iter().map(|p| canonicalize_best_effort(p)).collect();
    order.sort();
    order.dedup();
    let mut locks = Vec::with_capacity(order.len());
    for path in &order {
        locks.push(crate::registry::acquire_path_write_lock(path, &ctx.cancel).await?);
    }
    Ok(Held {
        _ledger: ledger,
        _paths: locks,
    })
}

/// Write `writes` in order, all or nothing, in a task that outlives the call.
/// `tool` and `done` (the call's result text on success) word the report made
/// when the call is dropped before it sees the outcome.
pub(crate) async fn land(
    ctx: &ToolCtx,
    tool: &'static str,
    writes: Vec<FileWrite>,
    held: Held,
    done: String,
) -> Result<(), ToolError> {
    let report = Report {
        host: ctx.host.clone(),
        tool,
        done,
    };
    let (tx, rx) = oneshot::channel();
    let host = ctx.host.clone();
    let agent = ctx.agent.clone();
    let bounced = report.clone();
    let in_flight = InFlight::start();
    tokio::spawn(async move {
        let written = write_all(&writes).await;
        record(host.as_ref(), &agent, &writes, &written).await;
        drop(held);
        if let Err(result) = tx.send(written.map_err(|failure| failure.error)) {
            bounced.send(&result);
        }
        drop(in_flight);
    });
    Pending {
        rx,
        report,
        read: false,
    }
    .get()
    .await
}

/// Write phases in flight, process-wide (owner: this module; one count per
/// task, taken back when it ends).
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
/// Woken when [`IN_FLIGHT`] drops to zero.
static SETTLED: LazyLock<Notify> = LazyLock::new(Notify::new);

/// One write phase counted in [`IN_FLIGHT`] for as long as it lives.
struct InFlight;

impl InFlight {
    fn start() -> Self {
        IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        if IN_FLIGHT.fetch_sub(1, Ordering::SeqCst) == 1 {
            SETTLED.notify_waiters();
        }
    }
}

/// Wait until no write phase is in flight, at most `timeout`; `false` when some
/// was still writing then. For the daemon's shutdown (see the module docs).
pub async fn settle_writes(timeout: Duration) -> bool {
    let settled = async {
        loop {
            // Created before the check, so a phase ending in between still wakes it.
            let notified = SETTLED.notified();
            if IN_FLIGHT.load(Ordering::SeqCst) == 0 {
                return;
            }
            notified.await;
        }
    };
    tokio::time::timeout(timeout, settled).await.is_ok()
}

/// A write phase that did not complete.
struct Failure {
    error: ToolError,
    /// Indices of files that hold the new text anyway (their restore failed).
    still_new: Vec<usize>,
}

async fn write_all(writes: &[FileWrite]) -> Result<(), Failure> {
    for (i, w) in writes.iter().enumerate() {
        #[cfg(test)]
        write_pause::reached(&w.full_path).await;
        let Err(error) = write_one(w).await else {
            continue;
        };
        if i == 0 {
            return Err(Failure {
                error,
                still_new: Vec::new(),
            });
        }
        let mut still_new = Vec::new();
        for (j, done) in writes[..i].iter().enumerate().rev() {
            if restore(done).await.is_err() {
                still_new.push(j);
            }
        }
        let outcome = if still_new.is_empty() {
            format!("the {i} file(s) already written were restored, so nothing changed")
        } else {
            let names: Vec<&str> = still_new.iter().map(|&j| writes[j].rel.as_str()).collect();
            format!(
                "restoring {} failed, so they hold the new text; the other files were restored",
                names.join(", ")
            )
        };
        return Err(Failure {
            error: ToolError::failed(format!("writing {} failed ({error}); {outcome}", w.rel)),
            still_new,
        });
    }
    Ok(())
}

async fn write_one(w: &FileWrite) -> Result<(), ToolError> {
    if w.create_parent
        && let Some(parent) = w.full_path.parent()
    {
        tokio::fs::create_dir_all(parent).await?;
    }
    write_atomic(&w.full_path, &w.new).await
}

async fn restore(w: &FileWrite) -> Result<(), ToolError> {
    match &w.original {
        Some(text) => write_atomic(&w.full_path, text).await,
        None => {
            tokio::fs::remove_file(&w.full_path).await?;
            crate::walk::invalidate_path(&w.full_path);
            Ok(())
        }
    }
}

/// Tell the ledger about every file that now holds its new text.
async fn record(
    host: &dyn ToolHost,
    agent: &AgentId,
    writes: &[FileWrite],
    written: &Result<(), Failure>,
) {
    let landed: Vec<&FileWrite> = match written {
        Ok(()) => writes.iter().collect(),
        Err(failure) => failure
            .still_new
            .iter()
            .filter_map(|&i| writes.get(i))
            .collect(),
    };
    for w in landed {
        host.ledger_record_write(agent, &w.full_path, &w.new).await;
    }
}

/// How the outcome reaches an agent whose call is gone.
#[derive(Clone)]
struct Report {
    host: Arc<dyn ToolHost>,
    tool: &'static str,
    done: String,
}

impl Report {
    fn send(&self, result: &Result<(), ToolError>) {
        let what = match result {
            Ok(()) => format!("the write ran to the end: {}", self.done),
            Err(err) => format!("the write then failed: {err}"),
        };
        let text = format!(
            "`{}` was interrupted after it had started writing; {what}",
            self.tool
        );
        self.host
            .report_landed(pled_harness_types::truncate_head_tail(&text, REPORT_CHARS));
    }
}

/// The call's end of the channel; see the module docs for who reports.
struct Pending {
    rx: oneshot::Receiver<Result<(), ToolError>>,
    report: Report,
    read: bool,
}

impl Pending {
    async fn get(mut self) -> Result<(), ToolError> {
        let got = (&mut self.rx).await;
        self.read = true;
        got.unwrap_or_else(|_| Err(ToolError::failed("the write task ended without a result")))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.read {
            return;
        }
        self.rx.close();
        if let Ok(result) = self.rx.try_recv() {
            self.report.send(&result);
        }
    }
}

/// A test can stop the write phase before a given file, drop the call, then
/// let the phase go on.
#[cfg(test)]
pub(crate) mod write_pause {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, LazyLock, Mutex};

    use tokio::sync::Notify;

    /// (reached, resume) for one paused path.
    pub(crate) type Pause = Arc<(Notify, Notify)>;

    static PAUSES: LazyLock<Mutex<HashMap<PathBuf, Pause>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    pub(crate) fn arm(path: &Path) -> Pause {
        let pause: Pause = Arc::new((Notify::new(), Notify::new()));
        PAUSES
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(path.to_path_buf(), pause.clone());
        pause
    }

    pub(super) async fn reached(path: &Path) {
        let pause = PAUSES
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(path);
        if let Some(pause) = pause {
            pause.0.notify_one();
            pause.1.notified().await;
        }
    }

    /// The first `report_landed` text of `host`, once the write task sent it.
    pub(crate) async fn wait_for_landed(host: &crate::test_support::StubToolHost) -> String {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                if let Some(text) = host
                    .landed
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .first()
                    .cloned()
                {
                    return text;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the write task never reported what landed"))
    }

    /// No `.name.pled-tmp-*` is left in `dir`.
    pub(crate) fn assert_no_temp_files(dir: &Path) {
        let leftovers: Vec<String> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.contains("pled-tmp"))
                    .collect()
            })
            .unwrap_or_default();
        assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
    }
}
