//! File ownership ledger: several agents (main + subagents) write one working tree
//! without worktrees and without silently clobbering each other.
//!
//! Per canonical path the session tracks the current version (content hash is
//! authoritative; len + mtime are only a pre-check for command side effects), who
//! wrote it, and per agent what it has seen: the version it is in sync with plus the
//! lines it re-read since. Rules (enforced by the `read`/`write`/`edit`/`multi_edit`
//! tools through `ToolHost`):
//! - `read` records the agent's view; `grep`/`glob` output does not count.
//! - A write to an existing file the agent never read is rejected (`read X first`).
//! - A write over a file that changed since the agent's read passes when it touches
//!   none of the changed lines (the agent is told what changed), and is rejected
//!   with who changed which lines plus the fresh anchored lines otherwise; those
//!   lines count as re-read, so one retry is enough.
//! - A replace across files (`WriteIntent::Replace`: `edit` with `files`) is
//!   computed on the current text under the lock and reviewed whole by the user, so
//!   an unread or changed file does not block it; it passes with a note.
//! - A successful write moves the writer's view to the new version; other agents
//!   keep theirs and see the change as drift.
//! - Content that differs from the last known version without a Pled Harness write is
//!   attributed to `external`; after a `bash` command, tracked paths whose stat
//!   changed are rehashed and attributed to the agent that ran it.
//! - Writers of one path are serialized by a per-path async lock held across read,
//!   check and write.
//! - Diffs never run under the state mutex: the call computes the diff it will need
//!   first (on a blocking thread when big) into a content-addressed memo
//!   ([`diff_memo`]), and the locked section only looks it up.
//! - Files above [`snapshot::MAX_LINE_SNAPSHOT_BYTES`] are snapshotted by whole-file
//!   hash only; a changed one is reported as "the file changed". A streamed range of
//!   such a file is recorded without hashing it ([`FileLedger::snapshot_read`],
//!   [`partial`]), so those lines can still be edited.
//!
//! State lives in memory per session (lost on daemon restart, so "read first"
//! applies again); nothing is persisted and nothing runs while idle. Caps: see
//! [`state::MAX_PATHS`], [`ranges::MAX_INTERVALS`] and [`locks::LOCK_MAP_CAP`].

mod borrow_scope;
mod borrows;
mod delta;
mod diff_memo;
mod entry;
mod locks;
mod partial;
mod ranges;
mod refresh;
mod render;
mod snapshot;
mod state;
mod types;

use std::ffi::OsStr;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use pled_harness_tools::WriteIntent;
use pled_harness_tools::host::BorrowMode;
use pled_harness_tools::read_delivery::{ReadSource, ReadVersion};
use pled_harness_types::AgentId;

pub use borrow_scope::BorrowScope;
pub use borrows::{BorrowGuard, MAX_BORROWS, MAX_BORROWS_PER_AGENT};
pub use delta::{
    DELTA_CONTEXT_LINES, DELTA_MAX_CHANGED_LINES, DELTA_MIN_FILE_LINES, DELTA_WORTH_PERCENT,
};
pub use locks::{LOCK_MAP_CAP, PathGuard};
pub use ranges::{LineRanges, MAX_INTERVALS};
pub use refresh::REFRESH_MAX_PATHS;
pub use snapshot::{Snapshot, Stat};
pub use state::{Drift, LedgerState, MAX_PATHS, Verdict, Writer};

/// Counters drained per turn by measurements (`FileLedger::take_metrics`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LedgerMetricsDelta {
    pub disjoint_passes: u64,
    pub conflict_retries: u64,
    pub delta_tokens_saved: u64,
}

impl LedgerMetricsDelta {
    pub fn is_empty(self) -> bool {
        self.disjoint_passes == 0 && self.conflict_retries == 0 && self.delta_tokens_saved == 0
    }
}

/// The session's file ledger. Owner: `Session::ledger`.
pub struct FileLedger {
    state: Mutex<LedgerState>,
    /// The state's diff memo, kept here so diffs can be primed without its lock.
    memo: Arc<diff_memo::DiffMemo>,
    borrows: Arc<Mutex<borrows::BorrowTable>>,
    locks: locks::PathLocks,
    refresh: refresh::RefreshGate,
    disjoint_passes: AtomicU64,
    conflict_retries: AtomicU64,
    delta_tokens_saved: AtomicU64,
}

impl Default for FileLedger {
    fn default() -> Self {
        Self::from_state(LedgerState::default())
    }
}

impl FileLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// A ledger tracking at most `cap` paths (tests).
    pub fn with_cap(cap: usize) -> Self {
        Self::from_state(LedgerState::with_cap(cap))
    }

    fn from_state(state: LedgerState) -> Self {
        Self {
            memo: state.memo(),
            state: Mutex::new(state),
            borrows: Arc::new(Mutex::new(borrows::BorrowTable::default())),
            locks: locks::PathLocks::default(),
            refresh: refresh::RefreshGate::default(),
            disjoint_passes: AtomicU64::new(0),
            conflict_retries: AtomicU64::new(0),
            delta_tokens_saved: AtomicU64::new(0),
        }
    }

    /// Atomically drain accumulated metrics deltas since the last call.
    pub fn take_metrics(&self) -> LedgerMetricsDelta {
        LedgerMetricsDelta {
            disjoint_passes: self.disjoint_passes.swap(0, Ordering::Relaxed),
            conflict_retries: self.conflict_retries.swap(0, Ordering::Relaxed),
            delta_tokens_saved: self.delta_tokens_saved.swap(0, Ordering::Relaxed),
        }
    }

    /// Clear tracked versions, active borrows, and accumulated metrics counters.
    pub fn clear(&self) {
        self.state().clear();
        self.borrows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        let _ = self.take_metrics();
    }

    /// Compute (and memoize) the diff `old` -> `new` that a locked section is about to
    /// ask for, on a blocking thread when it is big. Never called with the state lock
    /// held. Skipped when `old` is unknown, equal to `new` or already memoized.
    async fn prefetch(&self, old: Option<Arc<Snapshot>>, new: &Arc<Snapshot>) {
        let Some(old) = old else {
            return;
        };
        if old.hash == new.hash || self.memo.get(&old, new).is_some() {
            return;
        }
        if !diff_memo::DiffMemo::is_heavy(&old, new) {
            self.memo.diff(&old, new);
            return;
        }
        let (memo, new) = (self.memo.clone(), new.clone());
        // A join error only means the diff is computed inline under the lock instead.
        let _ = tokio::task::spawn_blocking(move || {
            memo.diff(&old, &new);
        })
        .await;
    }

    fn state(&self) -> MutexGuard<'_, LedgerState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Paths tracked right now.
    pub fn tracked_count(&self) -> usize {
        self.state().tracked_count()
    }

    pub(crate) fn tracked_paths(&self) -> Vec<PathBuf> {
        self.state().tracked_paths()
    }

    pub fn is_tracked(&self, key: &Path) -> bool {
        self.state().is_tracked(key)
    }

    /// Paths with a write lock held or awaited.
    pub fn locked_count(&self) -> usize {
        self.locks.count()
    }

    /// Lock every path (canonical, deduplicated, sorted so concurrent multi-path
    /// writers cannot deadlock) until the guards drop.
    pub async fn lock(&self, paths: &[PathBuf]) -> Vec<PathGuard> {
        let mut keys = Vec::with_capacity(paths.len());
        for p in paths {
            // Folded so two spellings of one file share one lock (and dedup).
            keys.push(ledger_key(p).await);
        }
        keys.sort();
        keys.dedup();
        let mut guards = Vec::with_capacity(keys.len());
        for key in keys {
            guards.push(self.locks.lock(key).await);
        }
        guards
    }

    /// Under the path lock: remember the version, but not a single seen line.
    /// No lock or file contents have to survive a batch's other operations.
    pub(crate) async fn snapshot_read(
        &self,
        agent: &AgentId,
        path: &Path,
        source: ReadSource<'_>,
    ) -> ReadVersion {
        let key = ledger_key(path).await;
        match source {
            ReadSource::File(text) => {
                let stat = stat_of(&key, text.len()).await;
                let snap = Snapshot::of(text);
                let hash = snap.hash;
                let total = snap.line_count();
                let base = self.state().peek_base(agent, &key);
                self.prefetch(base, &snap).await;
                self.state().observe(&key, snap, stat);
                ReadVersion::File { key, hash, total }
            }
            ReadSource::Window { first, lines } => {
                let Stat { len, mtime } = stat_of(&key, 0).await;
                let hashes = lines.iter().map(|line| snapshot::hash_line(line)).collect();
                ReadVersion::Window {
                    key,
                    len,
                    mtime,
                    first,
                    hashes,
                }
            }
        }
    }

    pub(crate) fn confirm_read(
        &self,
        agent: &AgentId,
        version: ReadVersion,
        lines: &[Range<usize>],
    ) {
        let mut state = self.state();
        match version {
            ReadVersion::File { key, hash, .. } => state.confirm_read(agent, &key, hash, lines),
            ReadVersion::Window {
                key,
                len,
                mtime,
                first,
                hashes,
            } => {
                for range in lines {
                    let seen = &hashes[range.start - first..range.end - first];
                    state.record_read_range(
                        agent,
                        &key,
                        Stat { len, mtime },
                        range.start,
                        seen.to_vec(),
                    );
                }
            }
        }
    }

    /// Decide a write (see `ToolHost::ledger_check`). `shown` is the path as the
    /// model knows it. `Ok` carries an optional note for the tool output, `Err` the
    /// model-facing rejection.
    pub async fn check(
        &self,
        agent: &AgentId,
        path: &Path,
        shown: &str,
        intent: WriteIntent,
        current: Option<&str>,
        proposed: Option<&str>,
    ) -> Result<Option<String>, String> {
        // Folded: on Windows another spelling of the path is the same file's entry.
        let key = ledger_key(path).await;
        let now = match current {
            Some(text) => Some((Snapshot::of(text), stat_of(&key, text.len()).await)),
            None => None,
        };
        let touched = match (current, proposed) {
            (Some(c), Some(p)) => Some(snapshot::touched(c, p)),
            _ => None,
        };
        let borrow_scope = match &touched {
            Some(ranges) => BorrowScope::Lines(ranges.clone()),
            None => BorrowScope::Whole,
        };
        let saw_disjoint_borrow =
            self.check_active_borrows(agent, &key, shown, BorrowMode::Exclusive, &borrow_scope)?;
        if let Some((snap, stat)) = &now {
            // A ranged read of a large file left the whole-file hash for now.
            let partial = if snap.whole_only {
                self.state().peek_partial(agent, &key)
            } else {
                None
            };
            if let Some(partial) = partial {
                let text = current.unwrap_or_default();
                let resolution = partial.resolve(stat, text, snap.line_count(), touched.as_deref());
                let pass = self
                    .state()
                    .apply_partial(agent, &key, snap.clone(), *stat, resolution);
                if pass {
                    return Ok(Some(render::partial_note(shown)));
                }
            }
            let base = self.state().peek_base(agent, &key);
            self.prefetch(base, snap).await;
        }
        let verdict = self.state().check(agent, &key, now, touched.as_deref());
        // A replace computed on the current text under the lock reverts nobody's
        // change and the user reviews all of it: unseen text does not block it.
        let replace = match intent {
            WriteIntent::Replace => true,
            WriteIntent::Write | WriteIntent::Edit | WriteIntent::Hashline => false,
        };
        match verdict {
            Verdict::Clean => {
                if saw_disjoint_borrow {
                    self.disjoint_passes.fetch_add(1, Ordering::Relaxed);
                }
                Ok(None)
            }
            Verdict::Disjoint(drift) => {
                self.disjoint_passes.fetch_add(1, Ordering::Relaxed);
                Ok(Some(render::disjoint_note(shown, &drift, agent)))
            }
            Verdict::NotRead if replace => Ok(Some(render::replace_unread_note(shown))),
            Verdict::NotRead => Err(render::not_read(shown)),
            Verdict::Conflict(drift) if replace => {
                Ok(Some(render::replace_drift_note(shown, &drift, agent)))
            }
            Verdict::Conflict(drift) => {
                self.conflict_retries.fetch_add(1, Ordering::Relaxed);
                let text = current.unwrap_or_default();
                let (message, shown_lines) = render::conflict(shown, &drift, agent, text, intent);
                if !shown_lines.is_empty() {
                    self.state().ack(agent, &key, &shown_lines);
                }
                Err(message)
            }
        }
    }

    /// `agent` (display `name`) wrote `content` to `path`.
    pub async fn record_write(&self, agent: &AgentId, name: &str, path: &Path, content: &str) {
        // Folded: on Windows another spelling of the path is the same file's entry.
        let key = ledger_key(path).await;
        let stat = stat_of(&key, content.len()).await;
        let snap = Snapshot::of(content);
        let prev = self.state().peek_current(&key);
        self.prefetch(prev, &snap).await;
        self.state().record_write(agent, name, &key, snap, stat);
    }

    /// After a command run by `agent` finished: stat the paths it may have changed
    /// (those `agent` has seen plus Pled Harness-written ones, at most
    /// [`REFRESH_MAX_PATHS`], most recently used first) in ONE `spawn_blocking`, and
    /// rehash only those whose len/mtime moved, attributing them to `agent`. No tree
    /// walk; a path another writer holds right now is skipped (its writer records
    /// it, or the next check sees it as external). A call already covered by a
    /// sweep of the same agent that began after the call returns at once.
    pub async fn refresh_after_exec(&self, agent: &AgentId, name: &str) {
        let want = self.refresh.request();
        let Some(_sweep) = self.refresh.enter(agent, want).await else {
            return;
        };
        let candidates = self.state().refresh_candidates(agent, REFRESH_MAX_PATHS);
        if candidates.is_empty() {
            return;
        }
        let changed = tokio::task::spawn_blocking(move || refresh::changed_paths(candidates))
            .await
            .unwrap_or_default();
        for key in changed {
            let Some(_guard) = self.locks.try_lock(key.clone()) else {
                continue;
            };
            let Ok(bytes) = tokio::fs::read(&key).await else {
                continue;
            };
            self.refresh.count_rehash();
            let snap = Snapshot::of(&String::from_utf8_lossy(&bytes));
            let stat = stat_of(&key, bytes.len()).await;
            self.state().refresh(agent, name, &key, snap, stat);
        }
    }

    /// Give `to` the seen state of `from` (the main turn detached into a subagent
    /// keeps what it read).
    pub fn copy_agent(&self, from: &AgentId, to: &AgentId) {
        self.state().copy_agent(from, to);
    }

    /// Compaction pin for `agent`: the files it read or wrote recently, their
    /// versions and outstanding "modified by another agent" warnings (at most
    /// [`render::DIGEST_MAX_LINES`] lines). `None` when it has seen no files.
    pub fn digest(&self, agent: &AgentId, cwd: &Path) -> Option<String> {
        let (inputs, omitted) = self.state().digest_inputs(agent, render::DIGEST_MAX_ROWS);
        // Folded like the row paths, or a Windows cwd (`\\?\C:\Users`, mixed case) is
        // no prefix of them and the model is shown absolute lowercase paths.
        let base = fold_key(&cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf()));
        // The diffs behind the drift lines run here, after the state lock is released.
        let rows: Vec<(String, state::DigestRow)> = inputs
            .into_iter()
            .map(|input| input.resolve(&self.memo))
            .map(|row| (shown_path(&row.path, &base), row))
            .collect();
        render::digest(&rows, omitted, agent)
    }
}

/// `path` relative to `cwd` when inside it, as the model sees paths.
pub fn shown_path(path: &Path, cwd: &Path) -> String {
    path.strip_prefix(cwd)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// The key a tracked path is stored under: on Windows two spellings of one
/// file (case, separators) fold together; elsewhere the path as given.
pub(crate) fn fold_key(path: &Path) -> PathBuf {
    pled_harness_types::path_key_of(path, cfg!(windows))
}

/// The key a path is tracked under: its [`canonical_key`], [`fold_key`]ed.
pub(crate) async fn ledger_key(path: &Path) -> PathBuf {
    fold_key(&canonical_key(path).await)
}

/// The ledger key: the canonical path, or for a path that does not exist yet the
/// canonical deepest existing ancestor joined with the rest (so a new file keeps its
/// key once created).
pub async fn canonical_key(path: &Path) -> PathBuf {
    let mut tail: Vec<&OsStr> = Vec::new();
    let mut cur = path;
    loop {
        if let Ok(mut base) = tokio::fs::canonicalize(cur).await {
            for segment in tail.iter().rev() {
                base.push(segment);
            }
            return base;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name);
                cur = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

async fn stat_of(key: &Path, fallback_len: usize) -> Stat {
    match tokio::fs::metadata(key).await {
        Ok(meta) => Stat {
            len: meta.len(),
            mtime: meta.modified().ok(),
        },
        Err(_) => Stat {
            len: u64::try_from(fallback_len).unwrap_or(u64::MAX),
            mtime: None,
        },
    }
}

#[cfg(test)]
impl FileLedger {
    async fn record_read(&self, agent: &AgentId, path: &Path, text: &str, lines: Range<usize>) {
        let version = self
            .snapshot_read(agent, path, ReadSource::File(text))
            .await;
        self.confirm_read(agent, version, std::slice::from_ref(&lines));
    }

    async fn record_read_range(&self, agent: &AgentId, path: &Path, first: usize, lines: &[&str]) {
        let version = self
            .snapshot_read(agent, path, ReadSource::Window { first, lines })
            .await;
        self.confirm_read(
            agent,
            version,
            std::slice::from_ref(&(first..first + lines.len())),
        );
    }
}

#[cfg(test)]
#[path = "ledger/borrows_tests.rs"]
mod borrows_tests;
#[cfg(test)]
#[path = "ledger/large_tests.rs"]
mod large_tests;
#[cfg(test)]
#[path = "ledger_tests.rs"]
mod ledger_tests;
#[cfg(test)]
#[path = "ledger/refresh_tests.rs"]
mod refresh_tests;
#[cfg(test)]
#[path = "ledger/tools_tests.rs"]
mod tools_tests;
