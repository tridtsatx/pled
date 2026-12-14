//! What the daemon knows about releases (`Reply::UpdateStatus`, `Event::UpdateStatus`).

use serde::{Deserialize, Serialize};

/// How to update the daemon's installation. The client may run on another OS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateSource {
    Shell,
    PowerShell,
    PackageManager,
    /// A known manager or installer, e.g. winget or Pled Setup.
    Managed(String),
}

impl Default for UpdateSource {
    fn default() -> Self {
        if cfg!(windows) {
            Self::PowerShell
        } else {
            Self::Shell
        }
    }
}

impl UpdateSource {
    /// Only locally defined installer commands may reach the clipboard.
    pub fn command(&self) -> Option<&'static str> {
        match self {
            Self::Shell => Some("curl -fsSL https://pled.sh | sh -s -- update"),
            Self::PowerShell => Some("irm https://pled.sh/install.ps1 | iex"),
            Self::PackageManager | Self::Managed(_) => None,
        }
    }
}

/// Where the daemon is in the update flow.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdatePhase {
    #[default]
    Idle,
    /// Asking the release server.
    Checking,
    /// Downloading and verifying a release.
    Installing,
    /// The new binary replaced the old one; running processes keep the old version
    /// until they restart.
    Installed { version: String },
    /// The last check or install failed.
    Failed { message: String },
}

/// Newest release for this build's variant against the running version.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    /// The running version (`1.1.0`).
    pub current: String,
    /// The newest published version for this variant; `None` before the first check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    /// `v3`, `v4`, `musl`, or `dev` for a build that is not a published release.
    pub variant: String,
    /// This daemon can replace its own binary: a release variant whose directory is
    /// writable and is not a package manager's.
    pub can_auto: bool,
    /// Who can update this installation when `can_auto` is false.
    #[serde(default)]
    pub source: UpdateSource,
    /// Unix seconds of the last answer from the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<i64>,
    #[serde(default)]
    pub phase: UpdatePhase,
}

impl UpdateStatus {
    /// A release newer than the running version exists.
    pub fn available(&self) -> bool {
        self.latest
            .as_deref()
            .is_some_and(|latest| crate::version_newer(latest, &self.current))
    }

    /// The version the notice names: a newer release, or the one just installed.
    pub fn notice_version(&self) -> Option<&str> {
        match &self.phase {
            UpdatePhase::Installed { version } => Some(version),
            UpdatePhase::Idle
            | UpdatePhase::Checking
            | UpdatePhase::Installing
            | UpdatePhase::Failed { .. }
                if self.available() =>
            {
                self.latest.as_deref()
            }
            UpdatePhase::Idle
            | UpdatePhase::Checking
            | UpdatePhase::Installing
            | UpdatePhase::Failed { .. } => None,
        }
    }
}

/// Numeric dotted version of `text`: `1.2.3-rc1+abc` is `[1, 2, 3]`. `None` when a
/// part is not a number.
pub fn parse_version(text: &str) -> Option<Vec<u64>> {
    let core = text.split(['-', '+']).next()?;
    let parts: Option<Vec<u64>> = core.split('.').map(|part| part.parse().ok()).collect();
    parts.filter(|parts| !parts.is_empty())
}

/// Whether version `a` is strictly newer than `b`: numeric, missing parts count as zero,
/// pre-release and build suffixes ignored. Unparsable input is never newer.
pub fn version_newer(a: &str, b: &str) -> bool {
    let (Some(mut a), Some(mut b)) = (parse_version(a), parse_version(b)) else {
        return false;
    };
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a > b
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod update_tests;
