//! Connection and session epochs, attachment attempts and snapshot sequence fences.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pled_harness_types::{Attach, Event, SessionId, SessionSnapshot};

use crate::{ClientEventContext, lock};

#[derive(Clone, Debug)]
pub(crate) struct AttachAttempt {
    pub(crate) request_id: u64,
    pub(crate) idempotency_key: String,
    pub(crate) target: Attach,
    pub(crate) history_limit: Option<u32>,
    pub(crate) after_item_seq: Option<u64>,
    pub(crate) session_epoch: u64,
    pub(crate) connection_epoch: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SnapshotObservation {
    pub(crate) monotonic: bool,
}

pub(crate) struct LifecycleState {
    connection_epoch: Arc<AtomicU64>,
    session_epoch: Arc<AtomicU64>,
    desired_attach: Arc<Mutex<Option<AttachAttempt>>>,
    attached_session: Arc<Mutex<Option<SessionId>>>,
    snapshot_seq: Arc<Mutex<u64>>,
    last_session_seq: Arc<Mutex<u64>>,
    pub(crate) transition_lock: Arc<Mutex<()>>,
}

impl LifecycleState {
    pub(crate) fn new(connection_epoch: u64) -> Self {
        Self {
            connection_epoch: Arc::new(AtomicU64::new(connection_epoch)),
            session_epoch: Arc::new(AtomicU64::new(0)),
            desired_attach: Arc::new(Mutex::new(None)),
            attached_session: Arc::new(Mutex::new(None)),
            snapshot_seq: Arc::new(Mutex::new(0)),
            last_session_seq: Arc::new(Mutex::new(0)),
            transition_lock: Arc::new(Mutex::new(())),
        }
    }

    pub(crate) fn context(&self) -> ClientEventContext {
        let _transition = lock(&self.transition_lock);
        self.context_unlocked()
    }

    pub(crate) fn session_event_floor(&self) -> u64 {
        let _transition = lock(&self.transition_lock);
        *lock(&self.last_session_seq)
    }

    pub(crate) fn is_context_current(&self, expected: &ClientEventContext) -> bool {
        let _transition = lock(&self.transition_lock);
        self.context_unlocked() == *expected
    }

    pub(crate) fn session(&self) -> Option<SessionId> {
        let _transition = lock(&self.transition_lock);
        lock(&self.attached_session).clone()
    }

    #[cfg(test)]
    pub(crate) fn begin_attach(
        &self,
        target: Attach,
        request_id: u64,
        idempotency_key: String,
    ) -> AttachAttempt {
        self.begin_attach_with_window(target, request_id, idempotency_key, None, None)
    }

    pub(crate) fn begin_attach_with_window(
        &self,
        target: Attach,
        request_id: u64,
        idempotency_key: String,
        history_limit: Option<u32>,
        after_item_seq: Option<u64>,
    ) -> AttachAttempt {
        let _transition = lock(&self.transition_lock);
        let attempt = AttachAttempt {
            request_id,
            idempotency_key,
            target,
            history_limit,
            after_item_seq,
            session_epoch: self.session_epoch.fetch_add(1, Ordering::AcqRel) + 1,
            connection_epoch: self.connection_epoch.load(Ordering::Acquire),
        };
        *lock(&self.desired_attach) = Some(attempt.clone());
        *lock(&self.attached_session) = None;
        *lock(&self.snapshot_seq) = 0;
        *lock(&self.last_session_seq) = 0;
        attempt
    }

    pub(crate) fn begin_detach(&self) {
        let _transition = lock(&self.transition_lock);
        self.session_epoch.fetch_add(1, Ordering::AcqRel);
        *lock(&self.desired_attach) = None;
        *lock(&self.attached_session) = None;
        *lock(&self.snapshot_seq) = 0;
        *lock(&self.last_session_seq) = 0;
    }

    pub(crate) fn desired_attach(&self) -> Option<AttachAttempt> {
        let _transition = lock(&self.transition_lock);
        lock(&self.desired_attach).clone()
    }

    pub(crate) fn retry_attach(&self, target: &Attach, request_id: u64) -> Option<AttachAttempt> {
        let _transition = lock(&self.transition_lock);
        let desired = lock(&self.desired_attach).clone()?;
        if &desired.target != target || lock(&self.attached_session).is_some() {
            return None;
        }
        let attempt = AttachAttempt {
            request_id,
            idempotency_key: desired.idempotency_key,
            target: desired.target,
            history_limit: desired.history_limit,
            after_item_seq: desired.after_item_seq,
            session_epoch: desired.session_epoch,
            connection_epoch: self.connection_epoch.load(Ordering::Acquire),
        };
        *lock(&self.desired_attach) = Some(attempt.clone());
        Some(attempt)
    }

    pub(crate) fn renew_attach_request_id(&self, request_id: u64) -> Option<AttachAttempt> {
        let _transition = lock(&self.transition_lock);
        let mut attempt = lock(&self.desired_attach).clone()?;
        attempt.request_id = request_id;
        attempt.connection_epoch = self.connection_epoch.load(Ordering::Acquire);
        *lock(&self.desired_attach) = Some(attempt.clone());
        Some(attempt)
    }

    pub(crate) fn remember_if_current(
        &self,
        attempt: &AttachAttempt,
        snapshot: &SessionSnapshot,
    ) -> Option<SnapshotObservation> {
        let _transition = lock(&self.transition_lock);
        if self.connection_epoch.load(Ordering::Acquire) != attempt.connection_epoch {
            return None;
        }
        self.remember_attached_unlocked(attempt, snapshot)
    }

    pub(crate) fn remember_reconnect(
        &self,
        attempt: &AttachAttempt,
        connection_epoch: u64,
        snapshot: &SessionSnapshot,
    ) -> Option<SnapshotObservation> {
        let _transition = lock(&self.transition_lock);
        if self.connection_epoch.load(Ordering::Acquire) != connection_epoch {
            return None;
        }
        self.remember_attached_unlocked(attempt, snapshot)
    }

    pub(crate) fn clear_failed_attach(
        &self,
        attempt: &AttachAttempt,
    ) -> Option<ClientEventContext> {
        let _transition = lock(&self.transition_lock);
        if self.connection_epoch.load(Ordering::Acquire) != attempt.connection_epoch
            || !self.outgoing_attach_is_current_unlocked(attempt)
        {
            return None;
        }
        *lock(&self.desired_attach) = None;
        *lock(&self.attached_session) = None;
        *lock(&self.snapshot_seq) = 0;
        *lock(&self.last_session_seq) = 0;
        Some(self.context_unlocked())
    }

    pub(crate) fn is_attach_current(&self, attempt: &AttachAttempt, session: &SessionId) -> bool {
        let _transition = lock(&self.transition_lock);
        self.connection_epoch.load(Ordering::Acquire) == attempt.connection_epoch
            && self.session_epoch.load(Ordering::Acquire) == attempt.session_epoch
            && lock(&self.desired_attach).as_ref().is_some_and(|desired| {
                desired.request_id == attempt.request_id
                    && desired.idempotency_key == attempt.idempotency_key
            })
            && lock(&self.attached_session).as_ref() == Some(session)
    }

    pub(crate) fn accepted_event_context(
        &self,
        seq: u64,
        event: &Event,
    ) -> Option<ClientEventContext> {
        let _transition = lock(&self.transition_lock);
        if !event.is_global() {
            if lock(&self.attached_session).is_none()
                || seq <= *lock(&self.snapshot_seq)
                || seq <= *lock(&self.last_session_seq)
            {
                return None;
            }
            let mut floor = lock(&self.last_session_seq);
            *floor = seq;
        }
        Some(self.context_unlocked())
    }

    pub(crate) fn accepted_resync_context(
        &self,
        current_seq: Option<u64>,
    ) -> Option<ClientEventContext> {
        let _transition = lock(&self.transition_lock);
        let floor = (*lock(&self.snapshot_seq)).max(*lock(&self.last_session_seq));
        if lock(&self.attached_session).is_none() || current_seq.is_some_and(|seq| seq <= floor) {
            return None;
        }
        Some(self.context_unlocked())
    }

    pub(crate) fn observe_snapshot(
        &self,
        snapshot: &SessionSnapshot,
    ) -> Option<SnapshotObservation> {
        let _transition = lock(&self.transition_lock);
        if lock(&self.attached_session).as_ref() != Some(&snapshot.meta.id) {
            return None;
        }
        let mut current = lock(&self.snapshot_seq);
        let monotonic = snapshot.seq >= *current;
        if !monotonic {
            return None;
        }
        *current = (*current).max(snapshot.seq);
        let mut floor = lock(&self.last_session_seq);
        *floor = (*floor).max(snapshot.seq);
        Some(SnapshotObservation { monotonic })
    }

    pub(crate) fn advance_connection(&self) -> u64 {
        let _transition = lock(&self.transition_lock);
        self.connection_epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(crate) fn commit_connection(
        &self,
        attempt: Option<&AttachAttempt>,
        snapshot_id: Option<&SessionId>,
        commit: impl FnOnce(),
    ) -> Option<ClientEventContext> {
        let _transition = lock(&self.transition_lock);
        let current_attempt = lock(&self.desired_attach).clone();
        let attached = lock(&self.attached_session).clone();
        let valid = match (attempt, snapshot_id) {
            (Some(attempt), Some(snapshot_id)) => {
                current_attempt.as_ref().is_some_and(|desired| {
                    desired.request_id == attempt.request_id
                        && desired.idempotency_key == attempt.idempotency_key
                        && desired.session_epoch == attempt.session_epoch
                        && desired.connection_epoch == attempt.connection_epoch
                }) && attached.as_ref() == Some(snapshot_id)
            }
            (None, None) => current_attempt.is_none() && attached.is_none(),
            _ => false,
        };
        if !valid {
            return None;
        }
        commit();
        Some(self.context_unlocked())
    }

    pub(crate) fn context_unlocked(&self) -> ClientEventContext {
        ClientEventContext {
            connection_epoch: self.connection_epoch.load(Ordering::Acquire),
            session_epoch: self.session_epoch.load(Ordering::Acquire),
            session: lock(&self.attached_session).clone(),
        }
    }

    pub(crate) fn outgoing_attach_is_current_unlocked(&self, attempt: &AttachAttempt) -> bool {
        self.connection_epoch.load(Ordering::Acquire) == attempt.connection_epoch
            && self.desired_attempt_is_current_unlocked(attempt)
    }

    fn desired_attempt_is_current_unlocked(&self, attempt: &AttachAttempt) -> bool {
        self.session_epoch.load(Ordering::Acquire) == attempt.session_epoch
            && lock(&self.desired_attach).as_ref().is_some_and(|desired| {
                desired.request_id == attempt.request_id
                    && desired.idempotency_key == attempt.idempotency_key
                    && desired.target == attempt.target
            })
    }

    fn remember_attached_unlocked(
        &self,
        attempt: &AttachAttempt,
        snapshot: &SessionSnapshot,
    ) -> Option<SnapshotObservation> {
        if !self.desired_attempt_is_current_unlocked(attempt) {
            return None;
        }
        let mut current = lock(&self.snapshot_seq);
        let monotonic = snapshot.seq >= *current;
        *current = (*current).max(snapshot.seq);
        drop(current);
        *lock(&self.desired_attach) = Some(AttachAttempt {
            request_id: attempt.request_id,
            idempotency_key: attempt.idempotency_key.clone(),
            target: Attach::Resume {
                session: snapshot.meta.id.clone(),
            },
            history_limit: attempt.history_limit,
            after_item_seq: None,
            session_epoch: attempt.session_epoch,
            connection_epoch: self.connection_epoch.load(Ordering::Acquire),
        });
        *lock(&self.attached_session) = Some(snapshot.meta.id.clone());
        let mut floor = lock(&self.last_session_seq);
        *floor = (*floor).max(snapshot.seq);
        Some(SnapshotObservation { monotonic })
    }
}

pub(super) fn clear_unacknowledged_attach_state(
    lifecycle: &LifecycleState,
    attempt: &AttachAttempt,
) {
    let _transition = lock(&lifecycle.transition_lock);
    if lifecycle.connection_epoch.load(Ordering::Acquire) != attempt.connection_epoch
        || lifecycle.session_epoch.load(Ordering::Acquire) != attempt.session_epoch
    {
        return;
    }
    let mut desired_guard = lock(&lifecycle.desired_attach);
    let Some(desired) = desired_guard.as_mut() else {
        return;
    };
    if desired.request_id != attempt.request_id
        || desired.idempotency_key != attempt.idempotency_key
        || desired.session_epoch != attempt.session_epoch
        || desired.connection_epoch != attempt.connection_epoch
    {
        return;
    }
    desired.target = attempt.target.clone();
    drop(desired_guard);
    *lock(&lifecycle.attached_session) = None;
    *lock(&lifecycle.snapshot_seq) = 0;
    *lock(&lifecycle.last_session_seq) = 0;
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod lifecycle_tests;
