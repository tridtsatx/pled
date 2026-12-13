//! Cached install/sign-in status of the external-CLI loop transports (Claude
//! Code, Antigravity).
//!
//! Probing spawns the CLIs and takes seconds, so `ListAuth` must never wait
//! for it: the reply carries the last known statuses, and a background probe
//! refreshes them and pushes `Event::AuthUpdated` for each transport provider.
//! The probe runs on `ListAuth` when the cache is older than
//! [`TRANSPORT_STATUS_TTL`] (so the first one after start) and after a config
//! reload — never at daemon start and never on a timer.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use pled_harness_transport::TransportStatus;
use pled_harness_types::Event;

use super::Core;

/// How long a probe result is trusted before `ListAuth` refreshes it.
pub(crate) const TRANSPORT_STATUS_TTL: Duration = Duration::from_secs(5 * 60);

/// Last probe result. Bounded by the number of registered loop transports.
#[derive(Default)]
pub(crate) struct TransportStatusCache {
    probed_at: Option<Instant>,
    statuses: BTreeMap<String, TransportStatus>,
}

impl TransportStatusCache {
    /// Whether a probe should run now.
    pub(crate) fn is_stale(&self, now: Instant) -> bool {
        self.probed_at
            .is_none_or(|at| now.saturating_duration_since(at) >= TRANSPORT_STATUS_TTL)
    }

    pub(crate) fn statuses(&self) -> &BTreeMap<String, TransportStatus> {
        &self.statuses
    }

    pub(crate) fn store(&mut self, statuses: BTreeMap<String, TransportStatus>, now: Instant) {
        self.statuses = statuses;
        self.probed_at = Some(now);
    }

    /// Forget the probe time (config changed) but keep the last statuses to
    /// show until the next probe lands.
    pub(crate) fn invalidate(&mut self) {
        self.probed_at = None;
    }
}

impl Core {
    /// The last known transport statuses (possibly empty before the first probe).
    pub(crate) fn cached_transport_statuses(&self) -> BTreeMap<String, TransportStatus> {
        self.transport_statuses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .statuses()
            .clone()
    }

    /// Mark the cache stale and start a probe (after a config reload).
    pub(crate) fn invalidate_transport_statuses(&self) {
        self.transport_statuses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .invalidate();
        self.refresh_transport_statuses_if_stale();
    }

    /// Start a background probe unless one is running or the cache is fresh.
    pub(crate) fn refresh_transport_statuses_if_stale(&self) {
        let stale = self
            .transport_statuses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_stale(Instant::now());
        if !stale || self.transport_probe_running.swap(true, Ordering::AcqRel) {
            return;
        }
        let (Some(weak), Ok(runtime)) = (
            self.self_weak.get().cloned(),
            tokio::runtime::Handle::try_current(),
        ) else {
            self.transport_probe_running.store(false, Ordering::Release);
            return;
        };
        runtime.spawn(async move {
            let Some(core) = weak.upgrade() else { return };
            let providers = core.providers();
            drop(core);
            let statuses = crate::auth::probe_transport_statuses(&providers).await;
            let Some(core) = weak.upgrade() else { return };
            core.transport_statuses
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .store(statuses.clone(), Instant::now());
            core.transport_probe_running.store(false, Ordering::Release);
            core.announce_transport_statuses(&statuses);
        });
    }

    /// Push the fresh status of every probed transport provider to clients.
    fn announce_transport_statuses(self: &Arc<Self>, statuses: &BTreeMap<String, TransportStatus>) {
        let store = self.load_auth_store();
        let config = self.config();
        for info in
            crate::auth::build_auth_status_with_transports(&store, &config.providers, statuses)
        {
            if statuses.contains_key(&info.id) {
                self.emit_global(Event::AuthUpdated(info));
            }
        }
    }
}

#[cfg(test)]
#[path = "transport_status_tests.rs"]
mod transport_status_tests;
