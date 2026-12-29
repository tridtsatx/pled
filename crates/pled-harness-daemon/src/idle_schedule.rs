//! When the daemon next has to wake up for idle housekeeping, as a pure state
//! machine: the loop feeds it observations and sleeps until [`IdleSchedule::next_deadline`]
//! (one-shot `sleep_until`), so an idle daemon holds no periodic timer.
//!
//! Three things are scheduled:
//! - idle shutdown: `idle_timeout` after the core went idle with nobody attached, never
//!   while remote control is on ([`IdleSchedule::set_remote_enabled`]: a phone cannot
//!   reach a daemon that exited);
//! - `malloc_trim`: [`TRIM_DELAY`] after the core went idle or catalog work finished,
//!   whichever was later, attached clients or not;
//! - idle-session eviction: at the deadline the core names
//!   ([`pled_harness_core::Core::next_eviction_deadline`]).
//!
//! Connections, session activity and catalog completions wake the loop to re-plan.

use std::time::{Duration, Instant};

/// How long the core must stay idle before freed heap pages are returned to the OS.
pub(crate) const TRIM_DELAY: Duration = Duration::from_secs(5);
/// Floor between two eviction passes that left a session due, so a candidate the
/// core cannot evict right now is retried later instead of spinning.
pub(crate) const EVICT_RETRY: Duration = Duration::from_secs(60);

/// What is due at an instant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Due {
    pub shutdown: bool,
    pub trim: bool,
    pub evict: bool,
}

#[derive(Debug)]
pub(crate) struct IdleSchedule {
    /// `daemon.idle_timeout_secs`; `None` when 0 (never shut down on idle).
    idle_timeout: Option<Duration>,
    /// Remote control is on: the daemon stays up with nobody attached.
    remote_enabled: bool,
    /// Since when nobody is attached and the core is idle.
    shutdown_since: Option<Instant>,
    core_idle: bool,
    trim_at: Option<Instant>,
    evict_at: Option<Instant>,
}

impl IdleSchedule {
    /// A daemon that just started counts as idle since `now`.
    pub(crate) fn new(now: Instant, idle_timeout: Option<Duration>) -> Self {
        Self {
            idle_timeout,
            remote_enabled: false,
            shutdown_since: Some(now),
            core_idle: true,
            trim_at: Some(now + TRIM_DELAY),
            evict_at: None,
        }
    }

    /// Whether remote control is on. Takes effect at the next [`Self::observe`]; turning it
    /// off restarts the idle-shutdown clock from there.
    pub(crate) fn set_remote_enabled(&mut self, enabled: bool) {
        self.remote_enabled = enabled;
    }

    /// Record the daemon's current state: `connections` attached, whether the core is idle
    /// and the eviction deadline it reports.
    pub(crate) fn observe(
        &mut self,
        now: Instant,
        connections: usize,
        core_idle: bool,
        evict_at: Option<Instant>,
    ) {
        if self.core_idle != core_idle {
            self.core_idle = core_idle;
            self.trim_at = core_idle.then(|| now + TRIM_DELAY);
        }
        if connections == 0 && core_idle && !self.remote_enabled {
            self.shutdown_since.get_or_insert(now);
        } else {
            self.shutdown_since = None;
        }
        self.evict_at = evict_at;
    }

    /// A client connected: the idle-shutdown clock restarts when it leaves.
    pub(crate) fn connection_opened(&mut self) {
        self.shutdown_since = None;
    }

    pub(crate) fn due(&self, now: Instant) -> Due {
        Due {
            shutdown: self.shutdown_deadline().is_some_and(|t| t <= now),
            trim: self.trim_at.is_some_and(|t| t <= now),
            evict: self.evict_at.is_some_and(|t| t <= now),
        }
    }

    /// Catalog work is not core activity. Coalesce its completions into one trim;
    /// during a turn the transition back to idle will arm it instead.
    pub(crate) fn catalog_finished(&mut self, now: Instant) {
        if self.core_idle {
            self.trim_at = Some(now + TRIM_DELAY);
        }
    }

    /// Large resident state was dropped (for example, an idle session evicted).
    /// Coalesce into one trim while idle; during busy work the return to idle
    /// will arm it instead.
    pub(crate) fn memory_freed(&mut self, now: Instant) {
        if self.core_idle {
            self.trim_at = Some(now + TRIM_DELAY);
        }
    }

    pub(crate) fn trimmed(&mut self) {
        self.trim_at = None;
    }

    /// An eviction pass ran; `next` is the deadline the core reports afterwards. A
    /// deadline already due is pushed [`EVICT_RETRY`] out.
    pub(crate) fn eviction_pass_done(&mut self, now: Instant, next: Option<Instant>) {
        self.evict_at = next.map(|t| if t <= now { now + EVICT_RETRY } else { t });
    }

    /// The earliest instant something becomes due; `None` when nothing is waiting
    /// (the loop then sleeps until an event).
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        [self.shutdown_deadline(), self.trim_at, self.evict_at]
            .into_iter()
            .flatten()
            .min()
    }

    fn shutdown_deadline(&self) -> Option<Instant> {
        Some(self.shutdown_since? + self.idle_timeout?)
    }
}

#[cfg(test)]
#[path = "idle_schedule_tests.rs"]
mod idle_schedule_tests;
