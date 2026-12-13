//! The client's UI-agnostic view of the notice lock (`alt+l`).
//!
//! The switch, the backlog and the pacing all live in the daemon: an
//! orchestrator-bound notification is an `Injection` in the core, and the
//! client never sees one. So this module is a *view* of what the daemon
//! reports, plus the badge data frontends read it from.

use pled_harness_i18n::t;
use pled_harness_types::SessionId;

/// What the lock is doing right now, as far as the reader is concerned. Plain
/// data, fed by `Event::NoticeLockChanged` — the daemon owns the policy, this
/// only describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockBadge {
    /// Whether the switch is on. `false` with a non-zero `held` means the
    /// backlog is draining, which reads differently from holding.
    pub locked: bool,
    /// Injections parked right now.
    pub held: usize,
    /// Injections a cap refused since the daemon started.
    pub dropped: u64,
}

impl LockBadge {
    /// `LOCK 3` while holding, `… 3` while draining.
    pub fn label(self) -> String {
        if self.locked {
            t!("app-lock-badge-holding", count = self.held)
        } else {
            format!("… {}", self.held)
        }
    }
}

/// What the daemon last reported for the attached session.
///
/// The default is a lock that is off and holding nothing: a client that has
/// seen no report yet agrees with the daemon, which starts unlocked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LockView {
    locked: bool,
    held: usize,
    dropped: u64,
}

impl LockView {
    /// Fold in one `Event::NoticeLockChanged`. The daemon is the only writer.
    pub fn apply(&mut self, _session: SessionId, locked: bool, held: usize, dropped: u64) {
        self.locked = locked;
        self.held = held;
        self.dropped = dropped;
    }

    /// The state to ask the daemon for on the next toggle.
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// Injections the daemon is holding.
    pub fn held(&self) -> usize {
        self.held
    }

    /// Injections a cap refused since the daemon started.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// What the indicator should say, `None` when there is nothing to say.
    pub fn badge(&self) -> Option<LockBadge> {
        if !self.locked && self.held == 0 {
            return None;
        }
        Some(LockBadge {
            locked: self.locked,
            held: self.held,
            dropped: self.dropped,
        })
    }

    /// One deterministic line for the debug view.
    pub fn stats_line(&self) -> String {
        match self.badge() {
            Some(badge) if badge.locked && self.dropped > 0 => t!(
                "app-lock-stats-holding-dropped",
                count = self.held,
                dropped = self.dropped
            ),
            Some(badge) if badge.locked => t!("app-lock-stats-holding", count = self.held),
            Some(_) => t!("app-lock-stats-draining", count = self.held),
            None => t!("app-lock-stats-off"),
        }
    }
}
