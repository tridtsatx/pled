//! A latest-value-wins slot in front of the store's ordered writer queue, for
//! state persisted as a full snapshot (the plan, the session meta).
//!
//! One `tokio::spawn` per write loses order (two tasks may reach the queue in
//! either order) and drops errors. Here a [`LatestWrite::put`] replaces the
//! value still waiting, and at most one task drains the slot, so the last value
//! put is the last one written, a burst collapses into its first and last
//! writes, and memory is one pending write. The task exists only while there is
//! something to write.

use std::fmt::Display;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

use pled_harness_types::SessionId;
use tokio::sync::Notify;

type Write = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

struct Pending {
    what: &'static str,
    session: SessionId,
    write: Write,
}

#[derive(Default)]
struct Slot {
    pending: Option<Pending>,
    flushing: bool,
}

#[derive(Default)]
struct Inner {
    slot: Mutex<Slot>,
    /// Woken when the draining task leaves: nothing pending, nothing running.
    idle: Notify,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(|p| p.into_inner())
    }

    async fn drain(self: Arc<Self>) {
        loop {
            let next = {
                let mut slot = self.lock();
                match slot.pending.take() {
                    Some(next) => next,
                    None => {
                        // Same lock as the empty check: a `put` after this
                        // sees `flushing == false` and spawns its own drain.
                        slot.flushing = false;
                        drop(slot);
                        self.idle.notify_waiters();
                        return;
                    }
                }
            };
            // No retry: a disk error does not heal in milliseconds, and the
            // next `put` writes a newer snapshot anyway.
            if let Err(error) = next.write.await {
                log::warn!(
                    "failed to persist {} of session {}: {error}",
                    next.what,
                    next.session
                );
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct LatestWrite {
    inner: Arc<Inner>,
}

impl LatestWrite {
    /// Queue `write` (a future that has not been polled; it must own its data)
    /// as the next write, replacing one that has not started. Needs a tokio
    /// runtime when no write is in flight.
    pub(crate) fn put<E: Display>(
        &self,
        what: &'static str,
        session: &SessionId,
        write: impl Future<Output = Result<(), E>> + Send + 'static,
    ) {
        let write: Write = Box::pin(async move { write.await.map_err(|e| e.to_string()) });
        let spawn = {
            let mut slot = self.inner.lock();
            slot.pending = Some(Pending {
                what,
                session: session.clone(),
                write,
            });
            !std::mem::replace(&mut slot.flushing, true)
        };
        if spawn {
            tokio::spawn(self.inner.clone().drain());
        }
    }

    /// Resolves once every write put so far has finished (or failed).
    pub(crate) async fn flush(&self) {
        loop {
            let notified = self.inner.idle.notified();
            tokio::pin!(notified);
            // Registered before the check: a drain finishing in between wakes us.
            notified.as_mut().enable();
            if !self.inner.lock().flushing {
                return;
            }
            notified.await;
        }
    }
}

#[cfg(test)]
#[path = "latest_write_tests.rs"]
mod latest_write_tests;
