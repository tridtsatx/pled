//! What the daemon knows about releases (`Reply::UpdateStatus`, `Event::UpdateStatus`).

use serde::{Deserialize, Serialize};

use crate::config::UpdateChannel;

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
        self.command_for(UpdateChannel::Stable)
    }

    /// Installer command for the given release channel.
    pub fn command_for(&self, channel: UpdateChannel) -> Option<&'static str> {
        match (self, channel) {
            (Self::Shell, UpdateChannel::Stable) => {
                Some("curl -fsSL https://pled.sh | sh -s -- update")
            }
            (Self::Shell, UpdateChannel::Nightly) => {
                Some("curl -fsSL https://pled.sh | sh -s -- update --channel nightly")
            }
            (Self::PowerShell, UpdateChannel::Stable) => {
                Some("irm https://pled.sh/install.ps1 | iex")
            }
            (Self::PowerShell, UpdateChannel::Nightly) => {
                Some("$env:PLED_CHANNEL='nightly'; irm https://pled.sh/install.ps1 | iex")
            }
            (Self::PackageManager | Self::Managed(_), _) => None,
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
    /// Configured update channel (`stable` or `nightly`).
    #[serde(default)]
    pub channel: UpdateChannel,
    /// Channel baked into the running daemon binary.
    #[serde(default)]
    pub running_channel: UpdateChannel,
    /// Channel of `latest`, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_channel: Option<UpdateChannel>,
}

impl UpdateStatus {
    /// A release newer than the running version exists on the same channel.
    pub fn available(&self) -> bool {
        !self.is_channel_switch()
            && self.target_channel.is_none_or(|tc| tc == self.channel)
            && self
                .latest
                .as_deref()
                .is_some_and(|latest| crate::version_newer(latest, &self.current))
    }

    /// Configured channel differs from the running build's channel.
    pub fn is_channel_switch(&self) -> bool {
        self.running_channel != self.channel
    }

    /// An install action is meaningful: either a newer same-channel release exists,
    /// or the user switched channels (including rolling back from nightly to stable).
    /// Returns `false` if `target_channel` is populated for a different channel than `channel`
    /// (preventing a stale cached listing from the previous channel from being installed).
    pub fn can_install_target(&self) -> bool {
        let Some(latest) = self.latest.as_deref() else {
            return false;
        };
        if self.target_channel.is_some_and(|tc| tc != self.channel) {
            return false;
        }
        if self.is_channel_switch() {
            latest != self.current
        } else {
            crate::version_newer(latest, &self.current)
        }
    }

    /// The version the notice names: a newer release, a pending channel switch, or
    /// the one just installed.
    pub fn notice_version(&self) -> Option<&str> {
        match &self.phase {
            UpdatePhase::Installed { version } => Some(version),
            UpdatePhase::Idle
            | UpdatePhase::Checking
            | UpdatePhase::Installing
            | UpdatePhase::Failed { .. }
                if self.available() || self.can_install_target() =>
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

/// Parses `X.Y.Z-nightly.YYYYMMDD` (or `X.Y.Z-nightly.YYYYMMDD.N`) into `(base, stamp)`.
pub fn parse_nightly_version(text: &str) -> Option<(Vec<u64>, Vec<u64>)> {
    let without_build = text.split('+').next()?;
    let (core, pre) = without_build.split_once("-nightly.")?;
    if core.is_empty() || !core.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let base: Option<Vec<u64>> = core.split('.').map(|part| part.parse().ok()).collect();
    let stamp: Option<Vec<u64>> = pre.split('.').map(|part| part.parse().ok()).collect();
    match (base, stamp) {
        (Some(b), Some(s)) if !b.is_empty() && !s.is_empty() => Some((b, s)),
        _ => None,
    }
}

/// Whether `text` is a valid plain numeric release version (`1.3.1`).
pub fn is_plain_version(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && parse_version(text).is_some()
}

/// Whether version `a` is strictly newer than `b`: numeric for stable versions,
/// `(base, nightly_stamp)` when both are nightly versions. Unparsable input is never newer.
pub fn version_newer(a: &str, b: &str) -> bool {
    if let (Some((mut ba, mut sa)), Some((mut bb, mut sb))) =
        (parse_nightly_version(a), parse_nightly_version(b))
    {
        let blen = ba.len().max(bb.len());
        ba.resize(blen, 0);
        bb.resize(blen, 0);
        if ba != bb {
            return ba > bb;
        }
        let slen = sa.len().max(sb.len());
        sa.resize(slen, 0);
        sb.resize(slen, 0);
        return sa > sb;
    }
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
