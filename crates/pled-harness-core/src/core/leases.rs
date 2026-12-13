//! Session leases and idle eviction after the last client detaches.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, RwLock};

use pled_harness_types::SessionId;

use super::Core;
use crate::CoreError;
use crate::session::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeaseKind {
    Attach,
    Request,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLease {
    session: SessionId,
    id: u64,
    kind: LeaseKind,
}

impl SessionLease {
    pub fn session(&self) -> &SessionId {
        &self.session
    }
}

#[derive(Default)]
pub(super) struct SessionLeases {
    next_id: AtomicU64,
    held: RwLock<BTreeMap<SessionId, BTreeSet<(LeaseKind, u64)>>>,
    detached: RwLock<BTreeSet<SessionId>>,
}

impl SessionLeases {
    pub(super) fn acquire(&self, session: &SessionId, kind: LeaseKind) -> SessionLease {
        let id = self.next_id.fetch_add(1, AtomicOrdering::SeqCst);
        self.held
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(session.clone())
            .or_default()
            .insert((kind, id));
        if kind == LeaseKind::Attach {
            self.detached
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(session);
        }
        SessionLease {
            session: session.clone(),
            id,
            kind,
        }
    }

    pub(super) fn release(&self, lease: &SessionLease) -> bool {
        let mut held = self
            .held
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(leases) = held.get_mut(&lease.session) else {
            return false;
        };
        leases.remove(&(lease.kind, lease.id));
        let mut detached = self
            .detached
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if lease.kind == LeaseKind::Attach {
            detached.insert(lease.session.clone());
        }
        if !leases.is_empty() {
            return false;
        }
        held.remove(&lease.session);
        detached.contains(&lease.session)
    }

    fn holds(&self, session: &SessionId) -> bool {
        self.held
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(session)
            .is_some_and(|leases| !leases.is_empty())
    }

    pub(super) fn has_detached_requests(&self) -> bool {
        let held = self.held.read().unwrap_or_else(|p| p.into_inner());
        let detached = self.detached.read().unwrap_or_else(|p| p.into_inner());
        held.iter().any(|(id, leases)| {
            detached.contains(id) && leases.iter().all(|(kind, _)| *kind == LeaseKind::Request)
        })
    }

    fn is_candidate(&self, session: &SessionId) -> bool {
        !self.holds(session)
            && self
                .detached
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .contains(session)
    }

    pub(super) fn count(&self, session: &SessionId, kind: LeaseKind) -> usize {
        self.held
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(session)
            .map(|leases| leases.iter().filter(|(held, _)| *held == kind).count())
            .unwrap_or(0)
    }

    pub(super) fn forget(&self, session: &SessionId) {
        self.held
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(session);
        self.detached
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(session);
    }
}

pub(super) struct RequestLease<'a> {
    core: &'a Core,
    lease: SessionLease,
}

impl Drop for RequestLease<'_> {
    fn drop(&mut self) {
        self.core.release_lease(&self.lease);
    }
}

#[derive(Clone, Default)]
pub struct IdleWatch {
    core: Option<std::sync::Weak<Core>>,
    // One receiver per remote embedding call, until its last usage row lands.
    embeddings: std::sync::OnceLock<tokio::sync::watch::Sender<()>>,
}

impl IdleWatch {
    pub(crate) fn attach(core: &Core) -> Self {
        Self {
            core: core.self_weak.get().cloned(),
            ..Self::default()
        }
    }

    pub(crate) fn core(&self) -> Option<Arc<Core>> {
        self.core.as_ref()?.upgrade()
    }

    pub(crate) fn start_embedding(
        &self,
        session: &Session,
    ) -> Option<tokio::sync::watch::Receiver<()>> {
        let core = self.core()?;
        // Register under the same lock as eviction, then check for an explicit close.
        let sessions = core.sessions.read().ok()?;
        if !std::ptr::eq(sessions.get(&session.id)?.as_ref(), session) {
            return None;
        }
        let closing = self
            .embeddings
            .get_or_init(|| tokio::sync::watch::Sender::new(()))
            .subscribe();
        (!session.closed.load(AtomicOrdering::SeqCst)).then_some(closing)
    }

    pub(crate) fn embedding_busy(&self) -> bool {
        self.embeddings
            .get()
            .is_some_and(|tx| tx.receiver_count() > 0)
    }

    pub(super) async fn drain_embeddings(&self) {
        if let Some(tx) = self.embeddings.get() {
            tx.send_replace(());
            tx.closed().await;
        }
    }

    pub(crate) fn notify(&self, session: &Session) {
        let Some(core) = self.core() else {
            return;
        };
        // Whatever the daemon's idle housekeeping decided from the core's state
        // (trim, eviction deadline, idle shutdown) may be stale now.
        core.activity.notify_one();
        if core.network.online() {
            core.update_activity();
        }
        if session.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        if !core.is_eviction_candidate(&session.id) {
            return;
        }
        core.spawn_idle_eviction(&session.id);
    }
}

impl Core {
    pub async fn attach_lease(&self, id: &SessionId) -> Result<SessionLease, CoreError> {
        let lifecycle_lock = self.session_lock(id);
        let lifecycle_guard = lifecycle_lock.lock().await;
        let Some(session) = self.session(id) else {
            return Err(CoreError::SessionNotFound(id.clone()));
        };
        let lease = self.leases.acquire(id, LeaseKind::Attach);
        drop(lifecycle_guard);
        // A client is about to look at the branch mark; the worktree may have
        // changed while nobody was watching.
        crate::git_mark::refresh(&session);
        self.spawn_idle_sweep();
        Ok(lease)
    }

    pub fn is_leased(&self, id: &SessionId) -> bool {
        self.leases.holds(id)
    }

    pub fn is_eviction_candidate(&self, id: &SessionId) -> bool {
        self.leases.is_candidate(id)
    }

    pub fn lease_count(&self, id: &SessionId, kind: LeaseKind) -> usize {
        self.leases.count(id, kind)
    }

    pub fn release_lease(&self, lease: &SessionLease) {
        if self.leases.release(lease) {
            self.activity.notify_one();
            self.spawn_idle_eviction(lease.session());
        }
    }

    pub(super) fn request_lease(&self, id: &SessionId) -> RequestLease<'_> {
        RequestLease {
            core: self,
            lease: self.leases.acquire(id, LeaseKind::Request),
        }
    }

    pub(crate) fn spawn_idle_eviction(&self, id: &SessionId) {
        if self.closing.load(AtomicOrdering::SeqCst) {
            return;
        }
        let Some(weak) = self.self_weak.get().cloned() else {
            return;
        };
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let id = id.clone();
        handle.spawn(async move {
            let Some(core) = weak.upgrade() else {
                return;
            };
            core.evict_if_idle(&id).await;
        });
    }

    fn spawn_idle_sweep(&self) {
        if self.closing.load(AtomicOrdering::SeqCst) {
            return;
        }
        let candidates: Vec<SessionId> = {
            let Ok(sessions) = self.sessions.read() else {
                return;
            };
            sessions
                .keys()
                .filter(|id| self.leases.is_candidate(id))
                .cloned()
                .collect()
        };
        if candidates.is_empty() {
            return;
        }
        let Some(weak) = self.self_weak.get().cloned() else {
            return;
        };
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        handle.spawn(async move {
            let Some(core) = weak.upgrade() else {
                return;
            };
            for id in candidates {
                core.evict_if_idle(&id).await;
            }
        });
    }

    pub async fn evict_if_idle(&self, id: &SessionId) -> bool {
        if self.closing.load(AtomicOrdering::SeqCst) {
            return false;
        }
        let lifecycle_lock = self.session_lock(id);
        let lifecycle_guard = lifecycle_lock.lock().await;
        if !self.leases.is_candidate(id) {
            return false;
        }
        let Some(session) = self.session(id) else {
            self.leases.forget(id);
            return false;
        };
        if session.has_live_work() {
            return false;
        }
        let unloaded = {
            let mut sessions = self
                .sessions
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match sessions.get(id) {
                Some(current)
                    if Arc::ptr_eq(current, &session)
                        && !self.is_leased(id)
                        && !session.idle_watch.embedding_busy() =>
                {
                    sessions.remove(id);
                    true
                }
                _ => false,
            }
        };
        if !unloaded {
            return false;
        }
        self.leases.forget(id);
        self.user_message_ids.write().await.remove(id);
        let agents: Vec<_> = session
            .agents
            .read()
            .map(|a| a.values().cloned().collect())
            .unwrap_or_default();
        for agent in agents {
            agent.close_external_session().await;
        }
        drop(session);
        crate::style_guard::forget_session(id);
        drop(lifecycle_guard);
        log::info!("evicted idle session {id}");
        true
    }
}

#[cfg(test)]
#[path = "leases_tests.rs"]
mod leases_tests;
