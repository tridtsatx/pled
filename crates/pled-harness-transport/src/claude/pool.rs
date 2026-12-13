//! Shared LRU process pool across all sessions of one `ClaudeTransport`.
//!
//! No idle timers: eviction happens strictly on demand when spawning a new
//! process would exceed `max_live`. Only idle processes are evicted; if every
//! live process is currently busy running a turn, the cap is soft (spawn anyway
//! and log a warning).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::ClaudeConfig;
use super::launch::{ProcessControl, SessionFiles, SpawnedProcess};
pub(crate) use super::pool_state::{
    AcquireForTurn, EvictionWork, SetModelCheckout, SpawnPlan, StdoutReader,
};
use super::pool_state::{DrainSlot, LiveSlot, PoolEntry, PoolState};
use crate::{EvictObserver, SessionSpec, TransportError};

/// Grace window when evicting an idle Claude Code process.
const EVICT_GRACE: Duration = Duration::from_millis(250);

pub(crate) struct ProcessPool {
    config: ClaudeConfig,
    max_live: usize,
    on_evict: Option<EvictObserver>,
    next_key: AtomicU64,
    state: Mutex<PoolState>,
}

impl ProcessPool {
    pub(crate) fn new(config: ClaudeConfig, on_evict: Option<EvictObserver>) -> Self {
        let max_live = config.max_live.max(1);
        Self {
            config,
            max_live,
            on_evict,
            next_key: AtomicU64::new(1),
            state: Mutex::new(PoolState {
                entries: HashMap::new(),
                tick: 0,
            }),
        }
    }

    pub(crate) fn config(&self) -> &ClaudeConfig {
        &self.config
    }

    pub(crate) fn register(&self, spec: SessionSpec) -> u64 {
        let key = self.next_key.fetch_add(1, Ordering::Relaxed);
        let resume = spec.resume.clone().filter(|s| !s.trim().is_empty());
        let pending_seed = if resume.is_some() {
            None
        } else {
            spec.seed
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        };
        let entry = PoolEntry {
            spec,
            files: None,
            live: None,
            busy: false,
            closed: false,
            last_used: 0,
            external_id: resume,
            last_emitted_session_id: None,
            pending_seed,
            interrupt_in_flight: Arc::new(AtomicBool::new(false)),
            drain: None,
        };
        if let Ok(mut guard) = self.state.lock() {
            guard.entries.insert(key, entry);
        }
        key
    }

    pub(crate) fn external_id(&self, key: u64) -> Option<String> {
        self.state
            .lock()
            .ok()?
            .entries
            .get(&key)?
            .external_id
            .clone()
    }

    pub(crate) fn is_closed(&self, key: u64) -> bool {
        self.state
            .lock()
            .ok()
            .and_then(|g| g.entries.get(&key).map(|e| e.closed))
            .unwrap_or(true)
    }

    fn lock_state(&self) -> Result<std::sync::MutexGuard<'_, PoolState>, TransportError> {
        self.state
            .lock()
            .map_err(|_| TransportError::Protocol("process pool lock poisoned".to_string()))
    }

    fn with_entry_mut(&self, key: u64, f: impl FnOnce(&mut PoolEntry)) {
        if let Ok(mut guard) = self.state.lock()
            && let Some(entry) = guard.entries.get_mut(&key)
        {
            f(entry);
        }
    }

    pub(crate) fn set_external_id(&self, key: u64, id: String) {
        self.with_entry_mut(key, |e| e.external_id = Some(id));
    }

    pub(crate) fn clear_pending_seed(&self, key: u64) {
        self.with_entry_mut(key, |e| e.pending_seed = None);
    }

    /// Reserve `key` for a turn. Atomically enforces single-turn-at-a-time per
    /// session and selects any LRU idle victims to evict before spawning.
    pub(crate) fn begin_turn(&self, key: u64) -> Result<AcquireForTurn, TransportError> {
        let mut guard = self.lock_state()?;
        let tick = guard.next_tick();
        let entry = guard
            .entries
            .get_mut(&key)
            .ok_or_else(|| TransportError::Protocol("session no longer registered".to_string()))?;

        if entry.closed {
            return Err(TransportError::Cancelled);
        }
        if let Some(drain) = &entry.drain {
            return Ok(AcquireForTurn::WaitDrain(drain.rx.clone()));
        }
        if entry.busy {
            return Err(TransportError::Protocol(
                "a turn is already running on this session".to_string(),
            ));
        }

        if let Some(slot) = entry.live.as_mut() {
            if slot.ctl.has_exited_sync() {
                entry.live = None;
            } else if let Some(reader) = slot.reader.take() {
                entry.busy = true;
                entry.last_used = tick;
                entry.interrupt_in_flight.store(false, Ordering::Release);
                return Ok(AcquireForTurn::Reuse {
                    ctl: Arc::clone(&slot.ctl),
                    reader,
                    last_emitted_session_id: entry.last_emitted_session_id.clone(),
                    pending_seed: entry.pending_seed.clone(),
                    interrupt_in_flight: Arc::clone(&entry.interrupt_in_flight),
                });
            } else {
                entry.live = None;
            }
        }

        entry.busy = true;
        entry.last_used = tick;
        entry.interrupt_in_flight.store(false, Ordering::Release);
        let spec = entry.spec.clone();
        let files = entry.files.clone();
        let resume_id = entry.external_id.clone();
        let last_emitted_session_id = entry.last_emitted_session_id.clone();
        let pending_seed = entry.pending_seed.clone();

        let (evictions, soft_overflow_live) = guard.collect_lru_evictions(key, self.max_live);
        Ok(AcquireForTurn::NeedSpawn(Box::new(SpawnPlan {
            spec,
            files,
            resume_id,
            last_emitted_session_id,
            pending_seed,
            evictions,
            soft_overflow_live,
        })))
    }

    /// Execute evictions outside the pool lock and notify the `EvictObserver`.
    pub(crate) async fn run_evictions(&self, evictions: Vec<EvictionWork>) {
        for work in evictions {
            work.ctl.shutdown_graceful(EVICT_GRACE).await;
            if let Some(observer) = &self.on_evict {
                observer(work.notice);
            }
        }
    }

    pub(crate) fn store_files(&self, key: u64, files: SessionFiles) {
        self.with_entry_mut(key, |e| {
            if e.files.is_none() {
                e.files = Some(files);
            }
        });
    }

    /// Install a freshly spawned process on a busy entry.
    pub(crate) fn install_spawned(
        &self,
        key: u64,
        spawned: SpawnedProcess,
    ) -> Result<(Arc<ProcessControl>, StdoutReader, Arc<AtomicBool>), TransportError> {
        let mut guard = self.lock_state()?;
        let tick = guard.next_tick();
        let Some(entry) = guard.entries.get_mut(&key) else {
            spawned.ctl.kill_sync();
            return Err(TransportError::Cancelled);
        };
        if entry.closed {
            entry.busy = false;
            drop(guard);
            spawned.ctl.kill_sync();
            return Err(TransportError::Cancelled);
        }

        let ctl = Arc::clone(&spawned.ctl);
        let interrupt_in_flight = Arc::clone(&entry.interrupt_in_flight);
        entry.live = Some(LiveSlot {
            ctl: spawned.ctl,
            reader: None,
        });
        entry.last_used = tick;
        Ok((ctl, spawned.reader, interrupt_in_flight))
    }

    /// Release `busy` after a failed or cancelled spawn before any live slot was installed.
    pub(crate) fn cancel_spawn(&self, key: u64) {
        self.with_entry_mut(key, |e| {
            e.busy = false;
            e.interrupt_in_flight.store(false, Ordering::Release);
        });
    }

    /// Register a background interrupt drain before spawning its task.
    pub(crate) fn register_drain(
        &self,
        key: u64,
        ctl: &Arc<ProcessControl>,
        rx: watch::Receiver<bool>,
    ) -> bool {
        let Ok(mut guard) = self.state.lock() else {
            return false;
        };
        let Some(entry) = guard.entries.get_mut(&key) else {
            return false;
        };
        if entry.closed
            || !entry
                .live
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(&s.ctl, ctl))
        {
            entry.busy = false;
            entry.interrupt_in_flight.store(false, Ordering::Release);
            return false;
        }
        entry.drain = Some(DrainSlot { rx, task: None });
        true
    }

    pub(crate) fn attach_drain_task(
        &self,
        key: u64,
        ctl: &Arc<ProcessControl>,
        task: JoinHandle<()>,
    ) {
        let mut kill = false;
        if let Ok(mut guard) = self.state.lock() {
            if let Some(entry) = guard.entries.get_mut(&key) {
                if entry.closed {
                    task.abort();
                    entry.drain = None;
                    kill = true;
                } else if let Some(drain) = entry.drain.as_mut() {
                    drain.task = Some(task);
                }
            } else {
                task.abort();
                kill = true;
            }
        } else {
            task.abort();
            kill = true;
        }
        if kill {
            ctl.kill_sync();
        }
    }

    /// Return an idle process to the pool after a turn (or interrupt drain) ends cleanly (`result`).
    pub(crate) fn finish_turn_clean(
        &self,
        key: u64,
        ctl: &Arc<ProcessControl>,
        reader: StdoutReader,
        last_emitted_session_id: Option<String>,
    ) {
        let mut kill_orphan = false;
        if let Ok(mut guard) = self.state.lock() {
            let tick = guard.next_tick();
            if let Some(entry) = guard.entries.get_mut(&key) {
                entry.busy = false;
                entry.drain = None;
                entry.interrupt_in_flight.store(false, Ordering::Release);
                entry.last_used = tick;
                if let Some(id) = last_emitted_session_id {
                    entry.last_emitted_session_id = Some(id);
                }
                if entry.closed {
                    entry.live = None;
                    kill_orphan = true;
                } else if let Some(slot) = entry.live.as_mut()
                    && Arc::ptr_eq(&slot.ctl, ctl)
                {
                    slot.reader = Some(reader);
                } else {
                    kill_orphan = true;
                }
            } else {
                kill_orphan = true;
            }
        } else {
            kill_orphan = true;
        }
        if kill_orphan {
            ctl.kill_sync();
        }
    }

    /// Mark the process dead after EOF or fatal IO error during a turn.
    pub(crate) fn finish_turn_dead(&self, key: u64, ctl: &Arc<ProcessControl>) {
        self.with_entry_mut(key, |e| {
            e.busy = false;
            e.drain = None;
            e.interrupt_in_flight.store(false, Ordering::Release);
            if e.live.as_ref().is_some_and(|s| Arc::ptr_eq(&s.ctl, ctl)) {
                e.live = None;
            }
        });
    }

    /// Called synchronously when `TurnStream` is dropped mid-turn without an interrupt
    /// or when an interrupt drain times out / fails.
    pub(crate) fn abort_turn_sync(&self, key: u64, ctl: &Arc<ProcessControl>) {
        self.finish_turn_dead(key, ctl);
        ctl.kill_sync();
    }

    pub(crate) fn active_control_for_interrupt(
        &self,
        key: u64,
    ) -> Option<(Arc<ProcessControl>, Arc<AtomicBool>)> {
        let guard = self.state.lock().ok()?;
        let entry = guard.entries.get(&key)?;
        if !entry.busy || entry.drain.is_some() {
            return None;
        }
        let ctl = entry.live.as_ref().map(|s| Arc::clone(&s.ctl))?;
        Some((ctl, Arc::clone(&entry.interrupt_in_flight)))
    }

    /// Checkout a session for `set_model(model, effort)`.
    pub(crate) fn begin_set_model(
        &self,
        key: u64,
        model: &str,
        effort: Option<pled_harness_types::Effort>,
    ) -> Result<SetModelCheckout, TransportError> {
        let mut guard = self.lock_state()?;
        let entry = guard
            .entries
            .get_mut(&key)
            .ok_or_else(|| TransportError::Protocol("session no longer registered".to_string()))?;

        if entry.closed {
            return Err(TransportError::Cancelled);
        }
        if let Some(drain) = &entry.drain {
            return Ok(SetModelCheckout::WaitDrain(drain.rx.clone()));
        }
        if entry.busy {
            return Err(TransportError::Unsupported(
                "cannot switch model while a turn is running",
            ));
        }

        if entry.live.as_ref().is_some_and(|s| s.ctl.has_exited_sync()) {
            entry.live = None;
        }
        let Some(slot) = entry.live.as_mut() else {
            entry.spec.model = model.to_string();
            entry.spec.effort = effort;
            return Ok(SetModelCheckout::UpdatedOffline);
        };
        if effort != entry.spec.effort {
            return Err(TransportError::Unsupported(
                "changing effort on a live Claude Code session requires reseeding",
            ));
        }
        let Some(reader) = slot.reader.take() else {
            entry.live = None;
            entry.spec.model = model.to_string();
            entry.spec.effort = effort;
            return Ok(SetModelCheckout::UpdatedOffline);
        };
        entry.busy = true;
        Ok(SetModelCheckout::Live {
            ctl: Arc::clone(&slot.ctl),
            reader,
        })
    }

    /// Return the process after `set_model` control exchange.
    pub(crate) fn finish_set_model(
        &self,
        key: u64,
        ctl: &Arc<ProcessControl>,
        reader: Option<StdoutReader>,
        new_model: Option<String>,
    ) {
        let mut kill_orphan = false;
        self.with_entry_mut(key, |entry| {
            entry.busy = false;
            if let Some(model) = new_model {
                entry.spec.model = model;
            }
            match reader {
                Some(r)
                    if !entry.closed
                        && entry
                            .live
                            .as_ref()
                            .is_some_and(|s| Arc::ptr_eq(&s.ctl, ctl)) =>
                {
                    if let Some(slot) = entry.live.as_mut() {
                        slot.reader = Some(r);
                    }
                }
                Some(_) => kill_orphan = true,
                None if entry
                    .live
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(&s.ctl, ctl)) =>
                {
                    entry.live = None;
                }
                None => {}
            }
        });
        if kill_orphan {
            ctl.kill_sync();
        }
    }

    pub(crate) fn take_for_close(
        &self,
        key: u64,
    ) -> (Option<Arc<ProcessControl>>, Option<SessionFiles>) {
        let Ok(mut guard) = self.state.lock() else {
            return (None, None);
        };
        let Some(entry) = guard.entries.get_mut(&key) else {
            return (None, None);
        };
        entry.closed = true;
        entry.abort_drain();
        (entry.live.take().map(|s| s.ctl), entry.files.take())
    }

    pub(crate) fn remove_on_drop(&self, key: u64) {
        if let Some(mut entry) = self
            .state
            .lock()
            .ok()
            .and_then(|mut g| g.entries.remove(&key))
        {
            entry.abort_drain();
            if let Some(slot) = entry.live {
                slot.ctl.kill_sync();
            }
            if let Some(files) = entry.files {
                files.cleanup();
            }
        }
    }
}
