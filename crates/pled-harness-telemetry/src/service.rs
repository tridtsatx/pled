//! The telemetry service of one process: the id, the period's counters, the state file
//! and the daily send. Everything that depends on time takes `now` (Unix seconds), so
//! the 24 h gate is testable with an injected clock.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pled_harness_telemetry_wire::Crash;
use pled_harness_types::{ClientFrontend, TelemetryConfig, TelemetryStatus};
use serde::{Deserialize, Serialize};

use crate::counters::{Counters, ToolClass};
use crate::files::{self, Files};
use crate::heartbeat::Heartbeat;
use crate::report::{self, AppFacts};
use crate::send::{self, SendError};
use crate::{crash, id, system};

/// A report goes out once a period is this old.
pub const PERIOD_SECS: u64 = 24 * 60 * 60;
/// The state file is rewritten at most this often while turns end (and on shutdown).
const SAVE_EVERY: Duration = Duration::from_secs(5 * 60);
/// After a failed send the next try waits this long, doubling per failure up to the cap.
const BACKOFF_BASE_SECS: u64 = 10 * 60;
pub(crate) const BACKOFF_MAX_SECS: u64 = 6 * 60 * 60;

/// What is kept across restarts while telemetry is on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Unix seconds the current period started.
    period_start: u64,
    /// Unix seconds of the last report the server accepted.
    last_sent: Option<u64>,
    verified_routes: bool,
    counters: Counters,
}

struct Inner {
    id: Option<String>,
    url: String,
    proxy: Option<String>,
    state: State,
    dirty: bool,
    last_saved: Option<Instant>,
    failures: u32,
    retry_after: u64,
}

pub struct Telemetry {
    files: Files,
    app: AppFacts,
    enabled: AtomicBool,
    sending: AtomicBool,
    heartbeat: Heartbeat,
    inner: Mutex<Inner>,
}

/// Clears `sending` however the send ends.
struct SendingGuard<'a>(&'a AtomicBool);

impl Drop for SendingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Telemetry {
    /// Off until [`Telemetry::apply`] says otherwise; reads only the id file.
    pub fn new(state_dir: PathBuf, app_version: &str) -> Self {
        let files = Files::in_dir(&state_dir);
        let stored = id::load(&files.id);
        Self {
            app: AppFacts::from_app_version(app_version),
            enabled: AtomicBool::new(false),
            sending: AtomicBool::new(false),
            heartbeat: Heartbeat::new(
                files.heartbeat.clone(),
                pled_harness_types::DEFAULT_TELEMETRY_URL,
            ),
            inner: Mutex::new(Inner {
                id: stored,
                url: pled_harness_types::DEFAULT_TELEMETRY_URL.to_string(),
                proxy: None,
                state: State::default(),
                dirty: false,
                last_saved: None,
                failures: 0,
                retry_after: 0,
            }),
            files,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The heartbeat ("N active today"), which works while the reports are off.
    pub fn heartbeat(&self) -> &Heartbeat {
        &self.heartbeat
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    /// Applies `[telemetry]` (and the proxy the daemon uses for its own requests).
    pub fn apply(
        &self,
        config: &TelemetryConfig,
        proxy: Option<&str>,
        now: u64,
    ) -> Result<(), SendError> {
        {
            let mut inner = self.lock();
            inner.url.clone_from(&config.url);
            inner.proxy = proxy.map(str::to_string);
        }
        self.heartbeat
            .configure(config.heartbeat, &config.url, proxy);
        self.set_enabled(config.enabled, now)
    }

    /// Turning it on makes the id (once) and starts a period; turning it off drops what
    /// was counted and the pending crashes, so nothing stays behind.
    pub fn set_enabled(&self, enabled: bool, now: u64) -> Result<(), SendError> {
        let mut inner = self.lock();
        if enabled {
            if inner.id.is_none() {
                let fresh = id::generate();
                id::store(&self.files.id, &fresh)?;
                inner.id = Some(fresh);
            }
            if !self.is_enabled() {
                inner.state = files::read_json(&self.files.state).unwrap_or_default();
                if !inner.state.verified_routes {
                    inner.state.counters.anonymize_legacy_models();
                    inner.state.verified_routes = true;
                    inner.dirty = true;
                }
                if inner.state.period_start == 0 || inner.state.period_start > now {
                    inner.state.period_start = now;
                    inner.dirty = true;
                }
                self.enabled.store(true, Ordering::Release);
            }
        } else if self.enabled.swap(false, Ordering::AcqRel) || self.files.state.exists() {
            inner.state = State::default();
            inner.dirty = false;
            inner.failures = 0;
            inner.retry_after = 0;
            files::remove(&self.files.state);
            files::remove(&self.files.crashes);
        }
        Ok(())
    }

    fn count(&self, f: impl FnOnce(&mut Counters)) {
        if !self.is_enabled() {
            return;
        }
        let mut inner = self.lock();
        if self.is_enabled() {
            f(&mut inner.state.counters);
            inner.dirty = true;
        }
    }

    /// A set per period: neither connection ids nor the number of windows are collected.
    pub fn record_frontend(&self, frontend: ClientFrontend) {
        if !self.is_enabled() {
            return;
        }
        let mut inner = self.lock();
        if self.is_enabled() && inner.state.counters.frontends.insert(frontend) {
            inner.dirty = true;
        }
    }

    pub fn record_turn(&self, provider: &str, model: &str, builtin: bool, failed: bool) {
        self.count(|c| c.turn(provider, model, builtin, failed));
    }

    pub fn record_tool(&self, name: &str, class: ToolClass, failed: bool) {
        self.count(|c| c.tool(name, class, failed));
    }

    pub fn record_bash(&self, failed: bool) {
        self.count(|c| c.bash(failed));
    }

    pub fn record_error(&self, kind: &str) {
        self.count(|c| c.error(kind));
    }

    /// Writes the state file when something changed and the last write is older than
    /// [`SAVE_EVERY`]. Called when a turn ends; there is no timer behind it.
    pub fn save_throttled(&self) {
        let mut inner = self.lock();
        if inner.dirty && inner.last_saved.is_none_or(|at| at.elapsed() >= SAVE_EVERY) {
            self.save_locked(&mut inner);
        }
    }

    /// Writes the state file now if something changed (shutdown).
    pub fn flush(&self) {
        let mut inner = self.lock();
        if inner.dirty {
            self.save_locked(&mut inner);
        }
    }

    fn save_locked(&self, inner: &mut Inner) {
        if !self.is_enabled() {
            return;
        }
        match files::write_json(&self.files.state, &inner.state) {
            Ok(()) => {
                inner.dirty = false;
                inner.last_saved = Some(Instant::now());
            }
            Err(err) => log::warn!("cannot save telemetry state: {err}"),
        }
    }

    /// Whether a report is due: on, a period at least 24 h old, past any retry backoff.
    pub fn due(&self, now: u64) -> bool {
        if !self.is_enabled() {
            return false;
        }
        let inner = self.lock();
        now >= inner.state.period_start.saturating_add(PERIOD_SECS) && now >= inner.retry_after
    }

    /// Sends the period's report when it is due. `None` when nothing was due or a send
    /// is already running. On success a new period starts; on failure the counts stay
    /// for the next trigger, which waits out a capped backoff.
    pub async fn send_if_due(&self, now: u64) -> Option<Result<(), SendError>> {
        if !self.due(now) || self.sending.swap(true, Ordering::AcqRel) {
            return None;
        }
        let _guard = SendingGuard(&self.sending);
        Some(self.send(now).await)
    }

    async fn send(&self, now: u64) -> Result<(), SendError> {
        let (id, url, proxy, start, taken) = {
            let mut inner = self.lock();
            let Some(id) = inner.id.clone() else {
                return Err(SendError::NoId);
            };
            let start = inner.state.period_start;
            let taken = std::mem::take(&mut inner.state.counters);
            inner.state.period_start = now;
            (id, inner.url.clone(), inner.proxy.clone(), start, taken)
        };
        let crashes: Vec<Crash> = crash::read(&self.files);
        let report = report::build(
            &self.app,
            system::collect(),
            &taken,
            crashes.clone(),
            start,
            now,
        );
        let result = match report.check() {
            Ok(()) => send::post(&url, proxy.as_deref(), &id, &report).await,
            Err(why) => Err(SendError::BadReport(why)),
        };
        let mut inner = self.lock();
        if !self.is_enabled() {
            return result;
        }
        match &result {
            Ok(()) => {
                inner.state.last_sent = Some(now);
                inner.failures = 0;
                inner.retry_after = 0;
                crash::forget(&self.files, &crashes);
            }
            Err(err) => {
                log::warn!("telemetry report not sent: {err}");
                let mut kept = taken;
                kept.merge(std::mem::take(&mut inner.state.counters));
                inner.state.counters = kept;
                inner.state.period_start = start;
                inner.failures = inner.failures.saturating_add(1);
                inner.retry_after = now.saturating_add(backoff_secs(inner.failures));
            }
        }
        inner.dirty = true;
        self.save_locked(&mut inner);
        result
    }

    pub fn errors_snapshot(&self) -> Vec<pled_harness_telemetry_wire::ErrorCount> {
        if !self.is_enabled() {
            return Vec::new();
        }
        self.lock().state.counters.errors.clone()
    }

    pub fn status(&self) -> TelemetryStatus {
        let inner = self.lock();
        TelemetryStatus {
            enabled: self.is_enabled(),
            page_url: inner
                .id
                .as_deref()
                .and_then(|id| send::page_url(&inner.url, id)),
            id: inner.id.clone(),
            last_sent: inner.state.last_sent,
        }
    }

    /// Replaces the id; what the old one sent stays on the server until it is deleted.
    pub fn new_id(&self) -> Result<(), SendError> {
        if !self.is_enabled() {
            return Err(SendError::Off);
        }
        let mut inner = self.lock();
        let fresh = id::generate();
        id::store(&self.files.id, &fresh)?;
        inner.id = Some(fresh);
        inner.state.last_sent = None;
        inner.dirty = true;
        Ok(())
    }

    /// Asks the server to delete everything it holds under the current id.
    pub async fn delete_remote(&self) -> Result<(), SendError> {
        let (id, url, proxy) = {
            let inner = self.lock();
            let id = inner.id.clone().ok_or(SendError::NoId)?;
            (id, inner.url.clone(), inner.proxy.clone())
        };
        send::delete(&url, proxy.as_deref(), &id).await?;
        let mut inner = self.lock();
        inner.state.last_sent = None;
        inner.dirty = true;
        Ok(())
    }
}

/// `10 min`, `20 min`, … capped at 6 h.
pub fn backoff_secs(failures: u32) -> u64 {
    BACKOFF_BASE_SECS
        .saturating_mul(1u64 << failures.saturating_sub(1).min(10))
        .min(BACKOFF_MAX_SECS)
}
