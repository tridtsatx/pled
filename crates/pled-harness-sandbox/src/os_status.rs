//! Whether the OS layer (bubblewrap / Seatbelt / restricted token) works in this
//! process. Shared between the runners, which *report* it, and the session
//! wiring, which turns an unavailable runner into a visible "degraded" warning
//! (default mode) or a refusal to run commands (strict mode,
//! [`SandboxPolicy::os_sandbox_required`](pled_harness_types::SandboxPolicy::os_sandbox_required)).
//!
//! A runner calls [`report_os_sandbox`] when it probes the host (daemon start)
//! and whenever creating a sandbox succeeds or fails for a reason that will
//! repeat (no `bwrap`, nested user namespaces forbidden). The last report wins.
//! Until anyone reports, [`os_sandbox_status`] is `None`: nothing is claimed
//! and no warning is shown.

use std::sync::RwLock;

/// Result of probing or using the OS sandbox runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OsSandboxStatus {
    /// Commands can be confined by the OS.
    Available,
    /// Filesystem confinement works, with limits the client must show.
    #[cfg(windows)]
    Partial { reason: String },
    /// They cannot; `reason` names the cause and, where known, the way out.
    Unavailable { reason: String },
}

impl OsSandboxStatus {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self::Unavailable {
            reason: reason.into(),
        }
    }

    pub fn is_available(&self) -> bool {
        match self {
            Self::Available => true,
            #[cfg(windows)]
            Self::Partial { .. } => true,
            Self::Unavailable { .. } => false,
        }
    }

    /// The limitation or reason for unavailability.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Available => None,
            #[cfg(windows)]
            Self::Partial { reason } => Some(reason),
            Self::Unavailable { reason } => Some(reason),
        }
    }
}

static STATUS: RwLock<Option<OsSandboxStatus>> = RwLock::new(None);

/// Record the runner's latest status for this process.
pub fn report_os_sandbox(status: OsSandboxStatus) {
    // A poisoned lock only means a panic elsewhere; the value is a plain enum.
    let mut slot = STATUS.write().unwrap_or_else(|err| err.into_inner());
    *slot = Some(status);
}

/// The latest reported status, `None` if no runner has reported yet.
pub fn os_sandbox_status() -> Option<OsSandboxStatus> {
    STATUS.read().unwrap_or_else(|err| err.into_inner()).clone()
}

#[cfg(test)]
#[path = "os_status_tests.rs"]
mod os_status_tests;
