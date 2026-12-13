//! The independent, default-on active-install heartbeat. Only activity triggers a send;
//! there is no idle timer. Its private state reserves the next attempt before HTTP starts,
//! and a random token changes each UTC day without opening the hourly gate.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use pled_harness_telemetry_wire::valid_alive_token;
use serde::{Deserialize, Serialize};

use crate::files::{read_bounded, remove, write_json};
use crate::send::{self, SendError};

/// At most one attempt per this many seconds, including failures and cancellations.
pub const PING_EVERY_SECS: u64 = 60 * 60;
const DAY_SECS: u64 = 24 * 60 * 60;
const MAX_STATE_BYTES: u64 = 4096;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    day: u64,
    value: String,
    /// A persisted deadline, never bypassed by day changes or a backwards clock.
    next_at: u64,
    #[serde(default)]
    failures: u32,
}

struct Inner {
    url: String,
    proxy: Option<String>,
    state: Option<State>,
    in_flight: Option<tokio::task::AbortHandle>,
}

pub struct Heartbeat {
    path: PathBuf,
    on: AtomicBool,
    sending: AtomicBool,
    inner: Mutex<Inner>,
}

/// Cancelling the caller also cancels HTTP, without undoing the persisted reservation.
struct SendingGuard<'a>(&'a Heartbeat);

impl Drop for SendingGuard<'_> {
    fn drop(&mut self) {
        let mut inner = self.0.lock();
        if let Some(task) = inner.in_flight.take() {
            task.abort();
        }
        self.0.sending.store(false, Ordering::Release);
    }
}

/// 128 random bits as lowercase hex.
fn generate() -> String {
    let bytes: [u8; 16] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn next_attempt(now: u64) -> Result<u64, SendError> {
    now.checked_add(PING_EVERY_SECS).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "heartbeat clock overflow").into()
    })
}

impl Heartbeat {
    /// Off until [`Heartbeat::configure`] says otherwise; reads nothing.
    pub fn new(path: PathBuf, url: &str) -> Self {
        Self {
            path,
            on: AtomicBool::new(false),
            sending: AtomicBool::new(false),
            inner: Mutex::new(Inner {
                url: url.to_string(),
                proxy: None,
                state: None,
                in_flight: None,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    /// Opt-out cancels HTTP and forgets both the token and the attempt deadline.
    pub fn configure(&self, on: bool, url: &str, proxy: Option<&str>) {
        let mut inner = self.lock();
        inner.url = url.to_string();
        inner.proxy = proxy.map(str::to_string);
        self.on.store(on, Ordering::Release);
        if !on {
            if let Some(task) = inner.in_flight.take() {
                task.abort();
            }
            inner.state = None;
            remove(&self.path);
        }
    }

    /// Checks the persisted gate. A backwards clock waits for the saved deadline.
    pub fn due(&self, now: u64) -> bool {
        if !self.is_on() {
            return false;
        }
        let mut inner = self.lock();
        if !self.is_on() {
            return false;
        }
        match self.state_for(&mut inner, now) {
            Ok(state) => now >= state.next_at,
            Err(err) => {
                log::debug!("heartbeat state unavailable: {err}");
                false
            }
        }
    }

    /// Reserve an hour before HTTP. Only a failure can extend that deadline.
    pub async fn send_if_due(&self, now: u64) -> Option<Result<(), SendError>> {
        if !self.is_on() || self.sending.swap(true, Ordering::AcqRel) {
            return None;
        }
        let _guard = SendingGuard(self);
        let (task, previous_failures) = {
            let mut inner = self.lock();
            if !self.is_on() {
                return None;
            }
            let state = match self.state_for(&mut inner, now) {
                Ok(state) => state,
                Err(err) => return Some(Err(err)),
            };
            if now < state.next_at {
                return None;
            }
            state.next_at = match next_attempt(now) {
                Ok(next) => next,
                Err(err) => return Some(Err(err)),
            };
            let day = now / DAY_SECS;
            if state.day != day {
                state.day = day;
                state.value = generate();
            }
            let previous_failures = std::mem::take(&mut state.failures);
            if let Err(err) = write_json(&self.path, state) {
                return Some(Err(err.into()));
            }
            let token = state.value.clone();
            let url = inner.url.clone();
            let proxy = inner.proxy.clone();
            let task =
                tokio::spawn(async move { send::post_alive(&url, proxy.as_deref(), &token).await });
            inner.in_flight = Some(task.abort_handle());
            (task, previous_failures)
        };
        let result = match task.await {
            Ok(result) => result,
            Err(err) if err.is_cancelled() => Err(SendError::Off),
            Err(err) => Err(SendError::Http(err.to_string())),
        };
        if let Err(err) = &result {
            log::debug!("heartbeat not sent: {err}");
            let mut inner = self.lock();
            // Opt-out takes the handle, even if the user re-enables before we resume.
            if inner.in_flight.is_some()
                && let Some(state) = &mut inner.state
            {
                state.failures = previous_failures.saturating_add(1);
                let backoff = crate::service::backoff_secs(state.failures);
                state.next_at = state.next_at.max(now.saturating_add(backoff));
                if let Err(err) = write_json(&self.path, state) {
                    log::warn!("cannot extend heartbeat backoff: {err}");
                }
            }
        }
        Some(result)
    }

    fn state_for<'a>(&self, inner: &'a mut Inner, now: u64) -> Result<&'a mut State, SendError> {
        if inner.state.is_none() {
            inner.state = Some(self.load(now)?);
        }
        // Inserted above, or already present; avoid a second copy of the token.
        inner.state.as_mut().ok_or(SendError::Off)
    }

    fn load(&self, now: u64) -> Result<State, SendError> {
        let stored = read_bounded(&self.path, MAX_STATE_BYTES)?;
        let Some(bytes) = stored else {
            return Ok(State {
                day: now / DAY_SECS,
                value: generate(),
                next_at: 0,
                failures: 0,
            });
        };
        if let Ok(state) = serde_json::from_slice::<State>(&bytes)
            && valid_alive_token(&state.value)
        {
            return Ok(state);
        }
        // Old token-only and broken files have no trustworthy attempt time. Quarantine
        // for an hour, persisting that deadline so restarting cannot reopen the gate.
        let legacy = std::str::from_utf8(&bytes).ok().and_then(|text| {
            let (day, token) = text.trim().split_once(' ')?;
            let day = day.parse::<u64>().ok()?;
            (day == now / DAY_SECS && valid_alive_token(token)).then(|| token.to_string())
        });
        let state = State {
            day: now / DAY_SECS,
            value: legacy.unwrap_or_else(generate),
            next_at: next_attempt(now)?,
            failures: 0,
        };
        write_json(&self.path, &state)?;
        Ok(state)
    }
}
