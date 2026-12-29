//! LRU live-session pool for [`super::AntigravityTransport`] with soft cap for busy turns.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, Weak};

use crate::antigravity::lock_unpoison;
use crate::{ANTIGRAVITY_ID, EvictNotice, EvictObserver};

/// Maximum simultaneously live sessions inside a single-process `agy acp` instance.
pub(crate) const MAX_SINGLE_PROCESS_SESSIONS: usize = 16;

/// Pool accounting mode matching how `agy acp` hosts sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PoolMode {
    /// Each live ACP session owns a ~250 MB worker -> LRU cap `config.max_live`.
    PerSession,
    /// Multiple sessions share one `agy acp` process -> LRU cap `MAX_SINGLE_PROCESS_SESSIONS`.
    SingleProcess,
}

impl PoolMode {
    pub(crate) fn cap(self, max_live: usize) -> usize {
        match self {
            Self::PerSession => max_live.max(1),
            Self::SingleProcess => MAX_SINGLE_PROCESS_SESSIONS,
        }
    }
}

/// Callback target invoked when the LRU pool evicts an idle session.
pub(crate) trait EvictableSession: Send + Sync {
    /// Closes the live ACP session handle while keeping `external_id` for transparent wake.
    fn begin_evict(
        &self,
    ) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>>;
}

struct PoolEntry {
    mode: PoolMode,
    external_id: Option<String>,
    live: bool,
    busy: bool,
    last_used_seq: u64,
    handle: Weak<dyn EvictableSession>,
}

/// One idle session selected for eviction outside the pool mutex.
pub(crate) struct EvictCandidate {
    #[cfg(test)]
    pub(crate) local_id: u64,
    pub(crate) notice: EvictNotice,
    pub(crate) handle: Weak<dyn EvictableSession>,
}

#[derive(Default)]
struct SessionPoolState {
    next_id: u64,
    seq: u64,
    entries: HashMap<u64, PoolEntry>,
}

impl SessionPoolState {
    fn next_seq(&mut self) -> u64 {
        self.seq = self.seq.saturating_add(1);
        self.seq
    }

    fn prune_dead(&mut self) {
        self.entries
            .retain(|_, entry| entry.handle.strong_count() > 0);
    }

    fn collect_evictions(
        &mut self,
        exclude_id: Option<u64>,
        reserve_slot: bool,
        mode: PoolMode,
        max_live: usize,
    ) -> Vec<EvictCandidate> {
        self.prune_dead();
        let cap = mode.cap(max_live);
        let target_limit = if reserve_slot {
            cap.saturating_sub(1)
        } else {
            cap
        };

        let mut live_count = self
            .entries
            .values()
            .filter(|e| e.live && e.mode == mode)
            .count();
        let mut evicted = Vec::new();
        while live_count > target_limit {
            let victim_id = self
                .entries
                .iter()
                .filter(|&(&id, e)| Some(id) != exclude_id && e.mode == mode && e.live && !e.busy)
                .min_by_key(|(_, e)| e.last_used_seq)
                .map(|(&id, _)| id);
            let Some(victim_id) = victim_id else {
                // Soft cap: never evict a busy session.
                break;
            };
            if let Some(victim) = self.entries.get_mut(&victim_id) {
                victim.live = false;
                live_count = live_count.saturating_sub(1);
                evicted.push(EvictCandidate {
                    #[cfg(test)]
                    local_id: victim_id,
                    notice: EvictNotice {
                        transport: ANTIGRAVITY_ID.to_string(),
                        external_id: victim.external_id.clone(),
                        cap,
                    },
                    handle: Weak::clone(&victim.handle),
                });
            }
        }
        evicted
    }
}

/// Thread-safe LRU session pool with zero background timers.
pub(crate) struct SessionPool {
    state: StdMutex<SessionPoolState>,
    evict_observer: Option<EvictObserver>,
}

impl std::fmt::Debug for SessionPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = lock_unpoison(&self.state).entries.len();
        f.debug_struct("SessionPool")
            .field("entries", &len)
            .field("has_observer", &self.evict_observer.is_some())
            .finish()
    }
}

impl SessionPool {
    pub(crate) fn new(evict_observer: Option<EvictObserver>) -> Self {
        Self {
            state: StdMutex::new(SessionPoolState::default()),
            evict_observer,
        }
    }

    /// Allocates a unique local session id before `session/new` / `resume` / `fork`.
    pub(crate) fn alloc_id(&self) -> u64 {
        let mut st = lock_unpoison(&self.state);
        st.next_id = st.next_id.saturating_add(1);
        st.next_id
    }

    /// Reserves capacity for activating `local_id` and returns idle LRU victims to evict.
    pub(crate) fn before_open(
        &self,
        local_id: u64,
        mode: PoolMode,
        max_live: usize,
    ) -> Vec<EvictCandidate> {
        let mut st = lock_unpoison(&self.state);
        let already_live = st.entries.get(&local_id).is_some_and(|e| e.live);
        st.collect_evictions(Some(local_id), !already_live, mode, max_live)
    }

    /// Registers an opened live session (initially idle unless `busy` is `true`).
    pub(crate) fn register_live(
        &self,
        local_id: u64,
        mode: PoolMode,
        external_id: String,
        busy: bool,
        handle: Weak<dyn EvictableSession>,
    ) {
        let mut st = lock_unpoison(&self.state);
        let seq = st.next_seq();
        st.entries.insert(
            local_id,
            PoolEntry {
                mode,
                external_id: Some(external_id),
                live: true,
                busy,
                last_used_seq: seq,
                handle,
            },
        );
    }

    /// Marks `local_id` as busy and live (collecting overflow idle victims if waking).
    pub(crate) fn mark_busy(
        &self,
        local_id: u64,
        mode: PoolMode,
        max_live: usize,
    ) -> Vec<EvictCandidate> {
        let mut st = lock_unpoison(&self.state);
        let seq = st.next_seq();
        let was_live = st.entries.get(&local_id).is_some_and(|e| e.live);
        let victims = st.collect_evictions(Some(local_id), !was_live, mode, max_live);
        if let Some(entry) = st.entries.get_mut(&local_id) {
            entry.mode = mode;
            entry.live = true;
            entry.busy = true;
            entry.last_used_seq = seq;
        }
        victims
    }

    /// Marks a turn finished and returns any idle sessions exceeding the cap.
    pub(crate) fn on_turn_finished(&self, local_id: u64, max_live: usize) -> Vec<EvictCandidate> {
        let mut st = lock_unpoison(&self.state);
        let seq = st.next_seq();
        let Some(entry) = st.entries.get_mut(&local_id) else {
            return Vec::new();
        };
        entry.busy = false;
        entry.last_used_seq = seq;
        let mode = entry.mode;
        st.collect_evictions(None, false, mode, max_live)
    }

    /// Updates the persisted external id of a live entry.
    pub(crate) fn set_external_id(&self, local_id: u64, external_id: String) {
        let mut st = lock_unpoison(&self.state);
        if let Some(entry) = st.entries.get_mut(&local_id) {
            entry.external_id = Some(external_id);
        }
    }

    /// Removes a closed session from pool tracking.
    pub(crate) fn remove(&self, local_id: u64) {
        lock_unpoison(&self.state).entries.remove(&local_id);
    }

    /// Executes evictions outside the pool mutex and fires `evict_observer`.
    pub(crate) async fn run_evictions(&self, candidates: Vec<EvictCandidate>) {
        for cand in candidates {
            let mut closed = false;
            if let Some(session) = cand.handle.upgrade()
                && let Some(fut) = session.begin_evict()
            {
                fut.await;
                closed = true;
            }
            if closed && let Some(observer) = &self.evict_observer {
                observer(cand.notice);
            }
        }
    }

    /// Spawns eviction cleanup onto the current runtime when one is active.
    pub(crate) fn spawn_evictions(self: &Arc<Self>, candidates: Vec<EvictCandidate>) {
        if candidates.is_empty() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let pool = Arc::clone(self);
            handle.spawn(async move {
                pool.run_evictions(candidates).await;
            });
        }
    }
}

#[cfg(test)]
#[path = "pool_tests.rs"]
mod pool_tests;
