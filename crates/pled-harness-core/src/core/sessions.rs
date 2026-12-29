//! Session management that needs no attached session: the paged, cwd-scoped
//! list, delete, rename, archive and the full-text search (`Request::{ListSessions,
//! DeleteSession, RenameSession, ArchiveSession, SearchSessions}`).
//!
//! Delete and rename hold the session's lifecycle lock (`session_lock`), the
//! one `open_session` takes: no attach can bring the session into memory
//! halfway through, and a resident session is changed in memory and in the
//! store together.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use pled_harness_store::PinOutcome;
use pled_harness_types::{
    BulkSessionFailure, BulkSessionOp, Event, MAX_PINNED_SESSIONS, Reply, SESSION_SEARCH_MIN_CHARS,
    SessionCursor, SessionId,
};

use super::{Core, LeaseKind};

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod sessions_tests;

fn error(message: impl Into<String>) -> Reply {
    Reply::Error {
        message: message.into(),
    }
}

/// A requested name as stored: trimmed, blank → `None` (back to the
/// first-prompt title). A name is one line — control characters would tear
/// the rows that print it.
fn normalize_name(name: Option<&str>) -> Result<Option<String>, &'static str> {
    let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) else {
        return Ok(None);
    };
    if name.chars().any(char::is_control) {
        return Err("a session name is one line of plain text");
    }
    Ok(Some(name.to_string()))
}

const MESSAGE_SLOTS: u64 = 1 << 16;

/// Translates a durable projected transcript `item_seq` to its SQLite `messages.seq`.
/// Returns `None` for live-only gap slots (notices, permissions, questions) and ids
/// outside the projected range.
fn persisted_item_message_seq(item_seq: u64) -> Option<u64> {
    if item_seq & MESSAGE_SLOTS == 0 {
        return None;
    }
    let msg_seq = crate::transcript::store_item_message_seq(item_seq)?;
    (msg_seq <= u64::from(u32::MAX)).then_some(msg_seq)
}

impl Core {
    pub(crate) async fn list_sessions_reply(
        &self,
        limit: u32,
        cwd: Option<&Path>,
        before: Option<&SessionCursor>,
    ) -> Reply {
        let filter = pled_harness_store::SessionFilter {
            cwd: cwd.map(Path::to_path_buf),
            limit,
        };
        match self.deps.store.list_sessions_page(&filter, before).await {
            Ok(page) => Reply::Sessions {
                sessions: page.sessions,
                cwd: filter.cwd,
                before: before.cloned(),
                next: page.next_cursor,
            },
            Err(e) => error(e.to_string()),
        }
    }

    /// Delete a stored session for good. Refused while a client is attached
    /// to it (it would lose the session under its feet; the requesting
    /// client's own session counts too) and while it runs work — turns,
    /// subagents, tasks, monitors. An idle resident session (cron-restored,
    /// or waiting for idle eviction) is closed first. Store rows go in one
    /// transaction; the session's task spools follow. Images stay: the image
    /// store is content-addressed and shared across sessions, and its own
    /// cap evicts what nothing uses.
    pub(crate) async fn delete_session_reply(&self, id: &SessionId) -> Reply {
        let lifecycle_lock = self.session_lock(id);
        let guard = lifecycle_lock.clone().lock_owned().await;
        self.finish_mutation(id, move |core, id| async move {
            let (reply, gone) = core.delete_locked(&id).await;
            drop(guard);
            if gone {
                core.prune_session_lock(&id, lifecycle_lock);
            }
            reply
        })
        .await
    }

    /// The delete under the lifecycle lock; `true` with the reply when the
    /// session no longer exists afterwards (deleted now, or never there).
    async fn delete_locked(&self, id: &SessionId) -> (Reply, bool) {
        let attached = self.leases.count(id, LeaseKind::Attach);
        if attached > 0 {
            let clients = if attached == 1 { "a client" } else { "clients" };
            return (
                error(format!(
                    "session {id} is open in {clients}; switch away from it first"
                )),
                false,
            );
        }
        if let Some(session) = self.session(id) {
            let work = session.running_work();
            if !work.is_none() {
                return (
                    error(format!("session {id} has {work}; stop it first")),
                    false,
                );
            }
            self.release_memory_lease(id);
            self.close_session_locked(id).await;
        }
        let tasks = match self.deps.store.list_tasks(id).await {
            Ok(tasks) => tasks,
            Err(e) => return (error(e.to_string()), false),
        };
        match self.deps.store.delete_session(id).await {
            Ok(true) => {}
            Ok(false) => return (error(format!("no session {id}")), true),
            Err(e) => return (error(e.to_string()), false),
        }
        for task in &tasks {
            self.deps.tasks.discard(&task.id);
        }
        self.forget_deleted(id).await;
        log::info!("deleted session {id} ({} tasks)", tasks.len());
        let reply = Reply::SessionDeleted {
            session: id.clone(),
        };
        (reply, true)
    }

    /// Drop `id`'s lifecycle-lock entry once the session is gone, so deleted
    /// and never-existing ids do not keep one each forever. Only an entry
    /// held by the map and by `lock` alone goes: a caller that already took
    /// its own clone keeps it, so two callers never lock different mutexes
    /// for one id (cloning happens under the map's write lock held here).
    fn prune_session_lock(&self, id: &SessionId, lock: Arc<tokio::sync::Mutex<()>>) {
        let mut locks = self
            .session_locks
            .write()
            .unwrap_or_else(|p| p.into_inner());
        if locks
            .get(id)
            .is_some_and(|held| Arc::ptr_eq(held, &lock) && Arc::strong_count(&lock) == 2)
        {
            locks.remove(id);
        }
    }

    /// Per-session bookkeeping that would otherwise point at a deleted id.
    async fn forget_deleted(&self, id: &SessionId) {
        self.idempotent_sessions
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .forget(id);
        self.user_message_ids.write().await.remove(id);
        self.deferred_recovery
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id);
        self.idle_since
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id);
    }

    /// Set or clear a session's name. A resident session changes in memory
    /// too, and its attached clients get `SessionUpdated`. `updated_at`
    /// stays: a rename is not activity, so the list order does not move.
    pub(crate) async fn rename_session_reply(&self, id: &SessionId, name: Option<&str>) -> Reply {
        let name = match normalize_name(name) {
            Ok(name) => name,
            Err(message) => return error(message),
        };
        let lifecycle_lock = self.session_lock(id);
        let guard = lifecycle_lock.clone().lock_owned().await;
        self.finish_mutation(id, move |core, id| async move {
            let reply = core.rename_locked(&id, name).await;
            drop(guard);
            if matches!(reply, Reply::Error { .. }) && core.session(&id).is_none() {
                // An id that names no session must not keep a lock entry.
                core.prune_session_lock(&id, lifecycle_lock);
            }
            reply
        })
        .await
    }

    async fn rename_locked(&self, id: &SessionId, name: Option<String>) -> Reply {
        let resident = self.session(id);
        let meta = match &resident {
            Some(session) => {
                let mut meta = session.meta.write().unwrap_or_else(|p| p.into_inner());
                meta.name = name;
                meta.clone()
            }
            None => match self.deps.store.get_session(id).await {
                Ok(Some(mut meta)) => {
                    meta.name = name;
                    meta
                }
                Ok(None) => return error(format!("no session {id}")),
                Err(e) => return error(e.to_string()),
            },
        };
        if let Err(e) = self.deps.store.upsert_session(&meta).await {
            return error(e.to_string());
        }
        if let Some(session) = resident {
            session.events.emit(Event::SessionUpdated(meta.clone()));
        }
        Reply::SessionRenamed { meta }
    }

    /// Hide or show a session in the list. Not activity: `updated_at` stays,
    /// and an attached or running session is fine (nothing is closed or
    /// deleted), so unlike a delete this never refuses on work in flight.
    pub(crate) async fn archive_session_reply(&self, id: &SessionId, archived: bool) -> Reply {
        match self.deps.store.set_session_archived(id, archived).await {
            Ok(true) => {}
            Ok(false) => return error(format!("no session {id}")),
            Err(e) => return error(e.to_string()),
        }
        match self.deps.store.get_session(id).await {
            Ok(Some(meta)) => Reply::SessionArchived { meta },
            Ok(None) => error(format!("no session {id}")),
            Err(e) => error(e.to_string()),
        }
    }

    /// Pin or unpin a session. Not activity either (`updated_at` stays); a resident session's
    /// in-memory header follows, so a later rename's reply does not carry a stale flag.
    pub(crate) async fn pin_session_reply(&self, id: &SessionId, pinned: bool) -> Reply {
        match self.deps.store.set_session_pinned(id, pinned).await {
            Ok(PinOutcome::Done) => {}
            Ok(PinOutcome::NoSuchSession) => return error(format!("no session {id}")),
            Ok(PinOutcome::TooMany) => {
                return error(format!(
                    "at most {MAX_PINNED_SESSIONS} sessions can be pinned; unpin one first"
                ));
            }
            Err(e) => return error(e.to_string()),
        }
        if let Some(session) = self.session(id) {
            session
                .meta
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .pinned = pinned;
        }
        match self.deps.store.get_session(id).await {
            Ok(Some(meta)) => Reply::SessionPinned { meta },
            Ok(None) => error(format!("no session {id}")),
            Err(e) => error(e.to_string()),
        }
    }

    /// Clone or branch a stored session into a new independent session.
    /// `upto_item_seq` is translated from the wire transcript item seq to the
    /// SQLite `messages.seq`; live-only items are rejected.
    pub(crate) async fn clone_session_reply(
        &self,
        session: &SessionId,
        upto_item_seq: Option<u64>,
        exclusive: bool,
        name: Option<&str>,
    ) -> Reply {
        let name = match normalize_name(name) {
            Ok(name) => name,
            Err(message) => return error(message),
        };
        let upto_seq = match upto_item_seq {
            Some(item_seq) => match persisted_item_message_seq(item_seq) {
                Some(seq) => Some(seq),
                None => {
                    return error(format!(
                        "cannot branch from live-only transcript item {item_seq}"
                    ));
                }
            },
            None => None,
        };
        let new_id = SessionId::generate();
        match self
            .deps
            .store
            .clone_session(session, &new_id, upto_seq, exclusive, name.as_deref())
            .await
        {
            Ok(meta) => {
                log::info!(
                    "cloned session {session} -> {} (upto_seq={upto_seq:?}, exclusive={exclusive})",
                    meta.id
                );
                Reply::SessionCloned { meta }
            }
            Err(e) => error(e.to_string()),
        }
    }

    /// Archive or delete each named session as the single requests would. One that refuses
    /// (open in a client, running work, gone) is reported and the rest go on; a repeated id
    /// is done once.
    pub(crate) async fn bulk_sessions_reply(
        &self,
        sessions: &[SessionId],
        op: BulkSessionOp,
    ) -> Reply {
        let mut seen = HashSet::new();
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for id in sessions.iter().filter(|id| seen.insert(*id)) {
            let reply = match op {
                BulkSessionOp::Archive => self.archive_session_reply(id, true).await,
                BulkSessionOp::Delete => self.delete_session_reply(id).await,
            };
            match reply {
                Reply::Error { message } => failed.push(BulkSessionFailure {
                    session: id.clone(),
                    message,
                }),
                _ => done.push(id.clone()),
            }
        }
        Reply::SessionsBulk { op, done, failed }
    }

    /// The message search, always answered with `SessionSearch` (a failure
    /// in `failed`), so a client waiting on its one search in flight is never
    /// left waiting. A query under the minimum length finds nothing here
    /// whatever the client checked; the store bounds the rest (read-only
    /// connection, time budget).
    pub(crate) async fn search_sessions_reply(
        &self,
        query: &str,
        limit: u32,
        cwd: Option<&Path>,
    ) -> Reply {
        let (hits, failed) = if query.trim().chars().count() < SESSION_SEARCH_MIN_CHARS {
            (Vec::new(), None)
        } else {
            match self.deps.store.search_sessions(query, cwd, limit).await {
                Ok(hits) => (hits, None),
                Err(pled_harness_store::StoreError::OutOfTime) => (
                    Vec::new(),
                    Some("the search took too long; more words narrow it".to_string()),
                ),
                Err(e) => (Vec::new(), Some(e.to_string())),
            }
        };
        Reply::SessionSearch {
            query: query.to_string(),
            cwd: cwd.map(Path::to_path_buf),
            hits,
            failed,
        }
    }
}
