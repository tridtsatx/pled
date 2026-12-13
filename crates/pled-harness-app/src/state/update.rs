//! The daemon's release status as the client holds it. A terminal frontend also says it
//! once in the transcript; the GUI has a chip in its top bar and leaves the transcript alone.

use pled_harness_i18n::t;
use pled_harness_types::{UpdatePhase, UpdateSource, UpdateStatus};

use super::ClientState;
use super::transcript::TranscriptRender;

#[cfg(test)]
#[path = "update_tests.rs"]
mod update_tests;

/// Manual instructions for the installation that actually owns the binary.
pub fn install_hint(source: &UpdateSource) -> String {
    match source {
        UpdateSource::Managed(owner) => t!("app-update-managed", owner = owner),
        UpdateSource::PackageManager => t!("app-update-package-manager"),
        UpdateSource::Shell | UpdateSource::PowerShell => {
            t!(
                "cli-update-install-hint",
                command = source.command().unwrap_or_default()
            )
        }
    }
}

fn notice(status: &UpdateStatus) -> Option<String> {
    let version = status.notice_version()?;
    if matches!(status.phase, UpdatePhase::Installed { .. }) {
        return Some(t!("app-update-installed", version = version));
    }
    let hint = if status.can_auto {
        t!("app-update-self")
    } else {
        install_hint(&status.source)
    };
    Some(t!("app-update-available", version = version, hint = hint))
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// A status (reply or event) arrived. With `update_notices` on, a release that is newer
    /// (or just installed) is announced once per version and phase.
    pub fn apply_update_status(&mut self, status: Box<UpdateStatus>) {
        if self.update_notices
            && let Some(text) = notice(&status)
        {
            let key = format!("{:?}/{text}", status.notice_version());
            if self.update_noticed.as_deref() != Some(key.as_str()) {
                self.update_noticed = Some(key);
                self.push_notice(text);
            }
        }
        self.update_status = Some(status);
        self.dirty = true;
    }
}
