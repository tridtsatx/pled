//! Graceful shutdown and teardown of resident sessions.

use std::sync::Arc;
use std::sync::atomic::Ordering as AtomicOrdering;

use pled_harness_types::SessionId;

use super::Core;
use crate::admission_stop::AdmissionStop;

/// How long shutdown waits for allowed file writes still landing
/// (`pled_harness_tools::settle_writes`): a batch of 200 files with an fsync each.
const SHUTDOWN_WRITE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

impl Core {
    /// Work a daemon exit would destroy, over every resident session
    /// ([`crate::session::Session::running_work`]); none lets a graceful
    /// shutdown proceed.
    pub fn running_work(&self) -> pled_harness_types::RunningWork {
        let sessions = match self.sessions.read() {
            Ok(s) => s,
            Err(p) => p.into_inner(),
        };
        sessions
            .values()
            .map(|session| session.running_work())
            .fold(pled_harness_types::RunningWork::default(), |sum, work| {
                pled_harness_types::RunningWork {
                    sessions: sum.sessions.saturating_add(work.sessions),
                    turns: sum.turns.saturating_add(work.turns),
                    tasks: sum.tasks.saturating_add(work.tasks),
                    monitors: sum.monitors.saturating_add(work.monitors),
                }
            })
    }

    /// Stop agents, kill the session's tasks, persist, drop from memory.
    pub async fn close_session(&self, id: &SessionId) {
        // The share goes back first, before anything that can return early: a
        // division held by a session that is closing is the exact leak the
        // lease exists to make impossible, and the "already gone" return below
        // must not skip it.
        self.release_memory_lease(id);
        let lifecycle_lock = self.session_lock(id);
        let _lifecycle_guard = lifecycle_lock.lock().await;
        self.close_session_locked(id).await;
    }

    /// The session's memory share goes back to the pool.
    pub(crate) fn release_memory_lease(&self, id: &SessionId) {
        if let Some(lease) = self
            .memory_leases
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(id)
        {
            drop(lease);
        }
    }

    /// [`Self::close_session`] for a caller already holding the session's
    /// lifecycle lock (`session_lock`) — the delete path, which must not let
    /// an attach reopen the session between closing and deleting it.
    pub(crate) async fn close_session_locked(&self, id: &SessionId) {
        let Some(session) = self.session(id) else {
            return;
        };
        session
            .closed
            .store(true, std::sync::atomic::Ordering::SeqCst);
        crate::hooks::session_end(&session);
        if let Some(main) = session.main_agent() {
            main.request_stop();
        }
        let agents = session
            .agents
            .read()
            .map(|a| a.values().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        for agent in &agents {
            agent.request_stop();
            agent.discard_pending_user_messages();
            agent.injections.clear();
            // The token is the signal a turn in flight is waiting on, so it goes
            // out before the drain below: a provider that never streams back only
            // leaves this loop through the cancellation.
            if let Some(cancel) = agent
                .cancel
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .as_ref()
            {
                cancel.cancel();
            }
        }
        let turn_guards = crate::session::lock_turns(&agents).await;
        crate::naming::drain_title(id).await;
        let _submit_guard = session.submit_lock.lock().await;
        for agent in &agents {
            let agent_id = agent.id();
            session.cancel_questions_for(&agent_id);
            session.cancel_permissions_for(&agent_id);
            session.ledger.release_agent(&agent_id);
            agent.close_external_session().await;
            // Only what the close interrupts becomes `Stopped`. A finished or
            // failed agent keeps its outcome: relabelled `Stopped`, it would
            // reopen as resumable and have its dropped history read back on
            // every resume.
            if !agent.status().is_live() {
                continue;
            }
            agent.set_status(pled_harness_types::AgentStatus::Stopped, None);
            let info = agent.info();
            if let Err(error) = session
                .store
                .upsert_agent(&session.id, &info, agent.prompt().as_deref())
                .await
            {
                log::warn!(
                    "failed to persist stopped agent {} of session {}: {error}",
                    info.id,
                    session.id
                );
            }
        }
        let _turn_guards = turn_guards;
        let tasks_before_close = session.tasks.list(Some(&session.id));
        self.tombstone_tasks(tasks_before_close.iter().map(|task| task.id.clone()));
        session.tasks.kill_session(&session.id).await;
        let tasks = session.tasks.list(Some(&session.id));
        for task in tasks.into_iter().filter(|task| task.status.is_terminal()) {
            if let Err(error) = session.store.upsert_task(&task).await {
                log::warn!(
                    "failed to persist task {} of session {}: {error}",
                    task.id,
                    session.id
                );
            }
        }
        for agent in &agents {
            let unresolved = match session
                .store
                .load_unresolved_message_admissions(&session.id, &agent.id())
                .await
            {
                Ok(unresolved) => unresolved,
                Err(error) => {
                    log::warn!(
                        "failed to load unresolved admissions for {}: {error}",
                        session.id
                    );
                    continue;
                }
            };
            session
                .mark_admissions_terminal(
                    unresolved.into_iter().map(|admission| admission.message_id),
                    AdmissionStop::Interrupted,
                )
                .await;
        }
        // The last plan and meta snapshots still queued must land before the
        // session leaves memory (and, on shutdown, before the store closes).
        session.plan_write.flush().await;
        session.meta_write.flush().await;
        {
            let mut sessions = self
                .sessions
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if sessions
                .get(id)
                .is_some_and(|current| Arc::ptr_eq(current, &session))
            {
                sessions.remove(id);
            }
        }
        session.ledger.clear();
        crate::style_guard::forget_session(id);
        crate::profile::forget_session_controls(id);
        self.leases.forget(id);
        self.user_message_ids.write().await.remove(id);
    }

    /// Close every session, stop the router, shut down tasks and MCP servers, close
    /// the store.
    pub async fn shutdown(&self) {
        self.closing.store(true, AtomicOrdering::SeqCst);
        let ids = self.session_ids();
        for id in ids {
            self.close_session(&id).await;
        }
        // A write the user allowed runs in a task of its own; let it land before
        // the runtime goes, or it is cut between two files of a batch.
        if !pled_harness_tools::settle_writes(SHUTDOWN_WRITE_WAIT).await {
            log::warn!(
                "shutdown: file writes still in flight after {}s; they may be cut short",
                SHUTDOWN_WRITE_WAIT.as_secs()
            );
        }
        self.deps.tasks.shutdown().await;
        tokio::task::yield_now().await;
        let router_handle = self
            .task_router
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(handle) = router_handle {
            handle.abort();
            let _ = handle.await;
        }
        self.deps.mcp.shutdown().await;
        self.deps.store.clone().close().await;
    }
}
