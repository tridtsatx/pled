//! Cached install/sign-in status of the external-CLI loop transports (Claude
//! Code, Antigravity).
//!
//! Probing spawns the CLIs and takes seconds, so `ListAuth` must never wait
//! for it: the reply carries the last known statuses, and a background probe
//! refreshes them and pushes `Event::AuthUpdated` for each transport provider.
//! The probe runs on `ListAuth` when the cache is older than
//! [`TRANSPORT_STATUS_TTL`] (so the first one after start) and after a change of
//! `[transports]` — never at daemon start and never on a timer.
//!
//! Persistence (`cache/transport-status.json`): the last probe survives a
//! restart so the first `ListAuth` already knows Claude Code / Antigravity
//! instead of reporting them as not configured for the seconds a probe takes.
//! - Cap: one entry per loop transport (two), a file of well under 1 KiB.
//! - Owner: this module writes it (atomically, tmp + rename, off the mutex, once
//!   per finished probe) and reads it once in `Core::with_network`.
//! - Invalidation: a record is used only when its version and the signature of
//!   `[transports]` match; a younger-than-TTL record is fresh, an older one is
//!   served but re-probed on the first `ListAuth`. Anything unreadable is empty.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pled_harness_transport::TransportStatus;
use pled_harness_types::{Config, Event};
use serde::{Deserialize, Serialize};

use super::Core;

/// How long a probe result is trusted before `ListAuth` refreshes it.
pub(crate) const TRANSPORT_STATUS_TTL: Duration = Duration::from_secs(5 * 60);

/// Bumped when the file's shape or the meaning of a status changes.
const DISK_VERSION: u32 = 1;

/// The persisted probe.
#[derive(Serialize, Deserialize)]
pub(crate) struct DiskRecord {
    version: u32,
    /// [`config_sig`] of the `[transports]` the probe ran with.
    config_sig: String,
    /// Unix milliseconds of the probe.
    probed_at_ms: u64,
    statuses: BTreeMap<String, TransportStatus>,
}

/// What a probe depends on: the CLI commands, args and env of `[transports]`.
pub(crate) fn config_sig(config: &Config) -> String {
    serde_json::to_string(&config.transports).unwrap_or_default()
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Last probe result. Bounded by the number of registered loop transports.
#[derive(Default)]
pub(crate) struct TransportStatusCache {
    probed_at: Option<Instant>,
    statuses: BTreeMap<String, TransportStatus>,
    /// [`config_sig`] the statuses belong to (written with them).
    config_sig: String,
}

impl TransportStatusCache {
    /// Restore the persisted probe at `path`. A missing, corrupt, other-version or
    /// other-config file gives an empty cache. `now`/`now_ms` are the same
    /// moment on the monotonic and the wall clock.
    pub(crate) fn load(path: &Path, config_sig: &str, now: Instant, now_ms: u64) -> Self {
        let empty = || Self {
            config_sig: config_sig.to_owned(),
            ..Self::default()
        };
        let Ok(bytes) = std::fs::read(path) else {
            return empty();
        };
        let Ok(record) = serde_json::from_slice::<DiskRecord>(&bytes) else {
            return empty();
        };
        if record.version != DISK_VERSION || record.config_sig != config_sig {
            return empty();
        }
        let age = Duration::from_millis(now_ms.saturating_sub(record.probed_at_ms));
        Self {
            // Older than the TTL (or older than the monotonic clock can say):
            // served as is, probed again on the first `ListAuth`.
            probed_at: (age < TRANSPORT_STATUS_TTL)
                .then(|| now.checked_sub(age))
                .flatten(),
            statuses: record.statuses,
            config_sig: record.config_sig,
        }
    }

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

    pub(crate) fn config_sig(&self) -> &str {
        &self.config_sig
    }

    pub(crate) fn set_config_sig(&mut self, sig: String) {
        self.config_sig = sig;
    }

    /// The record to persist for the current statuses, probed `now_ms`. Built
    /// under the cache's mutex, written after it is released ([`write_record`]).
    fn record(&self, now_ms: u64) -> DiskRecord {
        DiskRecord {
            version: DISK_VERSION,
            config_sig: self.config_sig.clone(),
            probed_at_ms: now_ms,
            statuses: self.statuses.clone(),
        }
    }
}

/// Write `record` to `path` atomically (tmp + rename). Best effort: a cache that
/// cannot be written only costs a probe wait after the next restart.
fn write_record(path: &Path, record: &DiskRecord) {
    let Ok(bytes) = serde_json::to_vec(record) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    if std::fs::write(&tmp, bytes).is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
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
            let sig_at_start = core
                .transport_statuses
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .config_sig()
                .to_owned();
            drop(core);
            let statuses = crate::auth::probe_transport_statuses(&providers).await;
            let Some(core) = weak.upgrade() else { return };
            let now_ms = unix_ms();
            let (record, current) = {
                let mut cache = core
                    .transport_statuses
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                let current = cache.config_sig() == sig_at_start;
                cache.store(statuses.clone(), Instant::now());
                if !current {
                    // `[transports]` changed while the CLIs were probed: what
                    // they said is shown, but is already out of date.
                    cache.invalidate();
                }
                (current.then(|| cache.record(now_ms)), current)
            };
            core.transport_probe_running.store(false, Ordering::Release);
            core.announce_transport_statuses(&statuses);
            if let Some(record) = record {
                let path = core.deps.paths.transport_status_cache_file();
                // Off the async worker and off the mutex; the file is tiny.
                let _ = tokio::task::spawn_blocking(move || write_record(&path, &record)).await;
            }
            if !current {
                core.refresh_transport_statuses_if_stale();
            }
        });
    }

    /// Restore the persisted probe at daemon start (`Core::with_network`).
    pub(crate) fn load_transport_statuses(config: &Config, path: &Path) -> TransportStatusCache {
        TransportStatusCache::load(path, &config_sig(config), Instant::now(), unix_ms())
    }

    /// `[transports]` changed (a new CLI command, args or env): the saved
    /// statuses belong to the old one, so mark them stale and probe again.
    pub(crate) fn transports_config_changed(&self, sig: String) {
        self.transport_statuses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .set_config_sig(sig);
        self.invalidate_transport_statuses();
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
