//! What a client is told about a session's sandbox (`Reply::SandboxStatus`,
//! `Event::SandboxStatus`): the mode in force, a project file waiting for the
//! user's approval, resolution warnings and a degraded OS layer. Display data
//! only; the enforcing policy never leaves the daemon.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::SandboxMode;
use crate::sandbox::NetworkPolicy;

/// Consent always carries every usable entry, never a sample of a larger grant.
pub const SANDBOX_STATUS_MAX_ITEMS: usize = crate::config::sandbox_config::MAX_LIST_ENTRIES;

/// What the project's `.pled/sandbox.toml` asks for beyond the user's own
/// configuration and nobody has approved. Approval covers the file content
/// and the resolved grants, so a prompt shows all three lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxConsentRequest {
    pub project_root: PathBuf,
    pub file: PathBuf,
    /// Digest of the project, file content and all resolved grants. The
    /// client echoes it in `Request::SandboxApprove` after showing the lists.
    pub sha256: String,
    pub allow_read: Vec<PathBuf>,
    pub allow_write: Vec<PathBuf>,
    pub network_allow: Vec<String>,
}

/// The OS layer (bubblewrap / Seatbelt) cannot be created here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxDegraded {
    /// Names the cause and, where known, the way out.
    pub reason: String,
    /// `strict` refuses to run commands without the OS layer; `default` runs
    /// them unconfined and keeps only the in-process file checks.
    pub commands_refused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxStatus {
    pub mode: SandboxMode,
    pub network: NetworkPolicy,
    pub project_root: PathBuf,
    /// Awaiting the user's decision; `None` when there is nothing to approve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_consent: Option<SandboxConsentRequest>,
    /// The project file's wider access is approved and in force.
    #[serde(default)]
    pub consent_approved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degraded: Option<SandboxDegraded>,
    /// Entries dropped and other oddities of the resolution, one line each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl SandboxStatus {
    /// Whether a client should show anything beyond the mode.
    pub fn needs_attention(&self) -> bool {
        self.pending_consent.is_some() || self.degraded.is_some() || !self.warnings.is_empty()
    }
}
