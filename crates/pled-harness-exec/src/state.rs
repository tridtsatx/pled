use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use pled_harness_types::{ExecConfig, TaskId, TaskInfo, TaskStatus};
use tokio::sync::broadcast;

use crate::admission::Admission;
use crate::buffer::HeadTailBuffer;
use crate::manager::TaskEvent;
use crate::progress::ProgressParser;
use crate::redact::Redactor;
use crate::resources::{GuardHost, KillSignal, ResourceGuard, ResourceNotice, TreeRoot};
use crate::spool::SpoolGc;
use crate::tree::{ProcessTree, Signal};

pub(crate) struct ManagedSpool {
    path: PathBuf,
    remove_on_cleanup: bool,
    cleanup_requested: AtomicBool,
}

impl ManagedSpool {
    pub(crate) fn new(path: PathBuf, remove_on_cleanup: bool) -> Self {
        Self {
            path,
            remove_on_cleanup,
            cleanup_requested: AtomicBool::new(false),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn request_cleanup(&self) {
        self.cleanup_requested.store(true, Ordering::Relaxed);
    }
}

impl Drop for ManagedSpool {
    fn drop(&mut self) {
        if self.remove_on_cleanup && self.cleanup_requested.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub(crate) struct TaskEntry {
    pub(crate) info: TaskInfo,
    /// [`crate::spec::TaskSpec::call`], carried on every `Output` event.
    pub(crate) call: Option<pled_harness_types::CallId>,
    pub(crate) spool: Arc<ManagedSpool>,
    /// Live tail of the output. `None` for a task hydrated from the store (it has no
    /// process; readers fall back to the spool) and no allocation until output arrives.
    pub(crate) buffer: Option<HeadTailBuffer>,
    pub(crate) parser: ProgressParser,
    pub(crate) version_tx: tokio::sync::watch::Sender<u64>,
    pub(crate) last_activity: std::time::Instant,
    pub(crate) stalled: bool,
    pub(crate) kill_requested: bool,
    /// The running process tree; `None` once the task is terminal (or was
    /// hydrated from disk).
    pub(crate) tree: Option<Arc<ProcessTree>>,
    pub(crate) kill_tx: tokio::sync::watch::Sender<bool>,
    pub(crate) supervisor: Option<tokio::task::JoinHandle<()>>,
    /// Spawn time, for the resource guard's young-tree protection.
    pub(crate) started: std::time::Instant,
    /// Never chosen as a resource-guard victim.
    pub(crate) protected: bool,
    /// Set when the resource guard stopped this task; reported in its output.
    pub(crate) guard_reason: Option<String>,
}

pub(crate) struct SharedState {
    pub(crate) spool_dir: PathBuf,
    pub(crate) config: RwLock<ExecConfig>,
    pub(crate) tasks: Mutex<HashMap<TaskId, TaskEntry>>,
    pub(crate) events: broadcast::Sender<TaskEvent>,
    pub(crate) guard: ResourceGuard,
    /// Niceness applied to spawned processes (0 = off).
    pub(crate) nice: AtomicI32,
    /// Admission queue for `exec.max_tasks` process slots (F4).
    pub(crate) admission: Arc<Admission>,
    /// When the next spool sweep is due (F5, see `spool.rs`).
    pub(crate) spool_gc: SpoolGc,
    /// The daemon's known secrets, cut out of process output as it is read.
    pub(crate) redactor: Redactor,
}

impl GuardHost for SharedState {
    fn roots(&self) -> Vec<TreeRoot> {
        let tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        tasks
            .values()
            .filter(|e| e.info.status == TaskStatus::Running)
            .filter_map(|e| {
                e.tree
                    .as_ref()
                    .and_then(|tree| tree.root())
                    .map(|pid| TreeRoot {
                        id: e.info.id.clone(),
                        pgid: pid,
                        started: e.started,
                        protected: e.protected,
                    })
            })
            .collect()
    }

    fn apply_kill(&self, id: &TaskId, signal: KillSignal, reason: &str) {
        let tree = {
            let mut tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = tasks.get_mut(id) else {
                return;
            };
            if entry.info.status.is_terminal() {
                return;
            }
            entry.kill_requested = true;
            if entry.guard_reason.is_none() {
                entry.guard_reason = Some(reason.to_string());
            }
            entry.tree.clone()
        };
        if let Some(tree) = tree {
            tree.signal_tree(match signal {
                KillSignal::Term => Signal::Terminate,
                KillSignal::Kill => Signal::Kill,
            });
        }
    }

    fn notice(&self, notice: ResourceNotice) {
        let _ = self.events.send(TaskEvent::Resource(notice));
    }
}

/// Finished tasks kept (entry and spool) daemon-wide before the oldest is
/// evicted with its spool. Well above `exec.max_tasks`: with a fleet of agents a
/// finished task must outlive the moment its owner gets to read its output.
pub(crate) const MAX_TERMINAL_TASKS: usize = 64;
/// Newest finished tasks that retain their in-RAM `HeadTailBuffer`; older terminal
/// tasks drop the buffer and fall back to their spool file on disk.
pub(crate) const MAX_TERMINAL_BUFFERS: usize = 16;

impl SharedState {
    pub(crate) fn exec_config(&self) -> ExecConfig {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Terminal tasks kept: [`MAX_TERMINAL_TASKS`], or `exec.max_tasks` when raised
    /// above it.
    pub(crate) fn terminal_keep(&self) -> usize {
        MAX_TERMINAL_TASKS.max(self.exec_config().max_tasks)
    }

    /// Evict the oldest terminal tasks beyond [`Self::terminal_keep`]; their spools are
    /// deleted once the returned entries (and any tail lease) are dropped.
    pub(crate) fn prune_terminal_overflow(
        &self,
        tasks: &mut HashMap<TaskId, TaskEntry>,
    ) -> Vec<TaskEntry> {
        let mut terminal: Vec<(u64, TaskId)> = tasks
            .iter()
            .filter(|(_, entry)| entry.info.status.is_terminal())
            .map(|(id, entry)| (entry.info.ended_at_ms.unwrap_or_default(), id.clone()))
            .collect();
        let overflow = terminal.len().saturating_sub(self.terminal_keep());
        if overflow == 0 && terminal.len() <= MAX_TERMINAL_BUFFERS {
            return Vec::new();
        }

        terminal.sort_unstable_by(|(left_time, left_id), (right_time, right_id)| {
            left_time
                .cmp(right_time)
                .then_with(|| left_id.cmp(right_id))
        });
        let evicted = terminal
            .drain(..overflow)
            .filter_map(|(_, id)| tasks.remove(&id))
            .collect::<Vec<_>>();
        for entry in &evicted {
            entry.spool.request_cleanup();
        }
        let drop_buffers = terminal.len().saturating_sub(MAX_TERMINAL_BUFFERS);
        for (_, id) in terminal.iter().take(drop_buffers) {
            if let Some(entry) = tasks.get_mut(id) {
                entry.buffer = None;
            }
        }
        evicted
    }
}
