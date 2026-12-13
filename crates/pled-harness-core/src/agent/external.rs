//! Per-agent external loop-transport session state and teardown helpers.

use std::collections::BTreeSet;
use std::sync::Arc;

use pled_harness_store::ExternalSessionRef;
use pled_harness_transport::TransportSession;
use pled_harness_types::{Effort, Message, ModelRoute, Role};

use crate::agent::Agent;
use crate::session::Session;
use crate::transport_mcp::TransportMcpEndpoint;

/// Cap on individually tracked user-message sequence numbers in [`SentUserSeqs`].
/// Owner: [`ExternalState`]; freed when the external session closes.
const MAX_TRACKED_USER_SEQS: usize = 4_096;

/// Model/effort change requested while an external turn was running.
/// Applied by `ensure_external_session` before the next `send`, or cleared when
/// closing the external session on switch to another provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingExternalRoute {
    pub route: ModelRoute,
    pub effort: Effort,
}

/// Bounded set of `Role::User` history sequence numbers already delivered to (or
/// seeded into) an open external session.
///
/// Tracks exact seqs rather than a single high-water mark so mid-turn steer
/// messages or restored admissions whose seq precedes an assistant reply are
/// never skipped. When `seqs` exceeds [`MAX_TRACKED_USER_SEQS`], the oldest
/// entries fold into `floor`.
#[derive(Default)]
pub(crate) struct SentUserSeqs {
    floor: Option<u64>,
    seqs: BTreeSet<u64>,
}

impl SentUserSeqs {
    pub(crate) fn from_rows(rows: &[(u64, Arc<Message>)]) -> Self {
        let mut tracker = Self::default();
        for (seq, msg) in rows {
            if msg.role == Role::User {
                tracker.mark(*seq);
            }
        }
        tracker
    }

    pub(crate) fn contains(&self, seq: u64) -> bool {
        self.floor.is_some_and(|f| seq <= f) || self.seqs.contains(&seq)
    }

    pub(crate) fn mark(&mut self, seq: u64) {
        if self.floor.is_some_and(|f| seq <= f) {
            return;
        }
        self.seqs.insert(seq);
        while self.seqs.len() > MAX_TRACKED_USER_SEQS {
            if let Some(oldest) = self.seqs.pop_first() {
                self.floor = Some(oldest);
            }
        }
    }

    pub(crate) fn mark_rows(&mut self, rows: &[(u64, Arc<Message>)]) {
        for (seq, msg) in rows {
            if msg.role == Role::User {
                self.mark(*seq);
            }
        }
    }
}

/// Live external CLI session and per-agent MCP socket owned by one [`Agent`].
pub(crate) struct ExternalState {
    pub transport_id: String,
    pub session: Arc<dyn TransportSession>,
    pub mcp: Arc<TransportMcpEndpoint>,
    pub model: String,
    pub effort: Effort,
    /// Hash of `(system_static, sorted tool names)` at session open.
    pub stable_hash: u64,
    /// Hash of `system_dynamic` last delivered to this external session.
    pub dynamic_hash: u64,
    /// Bounded `(heading, hash)` fingerprints of the last dynamic prompt sections.
    /// Owner: [`ExternalState`]; freed when the external session closes.
    pub dynamic_sections: Vec<(String, u64)>,
    pub sent_users: SentUserSeqs,
    closed: bool,
}

impl ExternalState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        transport_id: String,
        session: Arc<dyn TransportSession>,
        mcp: Arc<TransportMcpEndpoint>,
        model: String,
        effort: Effort,
        stable_hash: u64,
        dynamic_hash: u64,
        dynamic_sections: Vec<(String, u64)>,
        sent_users: SentUserSeqs,
    ) -> Self {
        Self {
            transport_id,
            session,
            mcp,
            model,
            effort,
            stable_hash,
            dynamic_hash,
            dynamic_sections,
            sent_users,
            closed: false,
        }
    }

    pub(crate) async fn close(mut self) {
        self.closed = true;
        self.session.close().await;
        self.mcp.shutdown().await;
    }
}

impl Drop for ExternalState {
    fn drop(&mut self) {
        if !self.closed {
            self.closed = true;
            let session = Arc::clone(&self.session);
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    session.close().await;
                });
            }
        }
    }
}

impl Agent {
    /// Restore or record the persisted `{transport, external_id}` reference in memory.
    pub(crate) fn set_persisted_external_session(&self, ext: Option<ExternalSessionRef>) {
        *self
            .persisted_external
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = ext;
    }

    pub(crate) fn persisted_external_session(&self) -> Option<ExternalSessionRef> {
        self.persisted_external
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Record or clear a deferred model/effort switch requested during an active turn.
    pub(crate) fn set_pending_external_route(&self, pending: Option<PendingExternalRoute>) {
        *self
            .pending_external_route
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = pending;
    }

    pub(crate) fn pending_external_route(&self) -> Option<PendingExternalRoute> {
        self.pending_external_route
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub(crate) fn take_pending_external_route(&self) -> Option<PendingExternalRoute> {
        self.pending_external_route
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
    }

    /// Close the live external CLI session and shut down its MCP socket while
    /// keeping any persisted external session id for future resume.
    pub(crate) async fn close_external_session(&self) {
        let state = self.external.lock().await.take();
        if let Some(state) = state {
            state.close().await;
        }
    }

    /// Close the live external session AND forget its persisted external id in
    /// memory and SQLite (used on compaction, `/clear`, and model/provider switch
    /// when in-place `set_model` is unavailable).
    pub(crate) async fn reset_external_session(&self, session: &Session) {
        self.close_external_session().await;
        self.set_persisted_external_session(None);
        if let Err(err) = session
            .store
            .set_agent_external_session(&session.id, &self.id(), None)
            .await
        {
            log::warn!(
                "failed to clear persisted external session: session={} agent={}: {err}",
                session.id,
                self.id()
            );
        }
    }

    /// Best-effort synchronous teardown for sync eviction paths: drops the live
    /// state (removing the MCP socket via `Drop`) and spawns async `close()` if
    /// a tokio runtime is active.
    pub(crate) fn close_external_session_best_effort(&self) {
        if let Ok(mut guard) = self.external.try_lock()
            && let Some(state) = guard.take()
        {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    state.close().await;
                });
            } else {
                drop(state);
            }
        }
    }
}
