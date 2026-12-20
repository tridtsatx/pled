//! Settings › Updates and the top bar chip: what they say about the daemon's
//! [`UpdateStatus`]. Pure functions of the status and the clock, tested without a window.

use pled_harness_i18n::t;
use pled_harness_types::{UpdatePhase, UpdateSource, UpdateStatus};

use super::settings_remote_logic::ago;

/// The running build: `1.1.0 (v3)`, `1.1.0 (development build)`.
pub fn running_line(status: &UpdateStatus) -> String {
    if status.variant == "dev" {
        t!("settings-update-running-dev", version = &status.current)
    } else {
        format!("{} ({})", status.current, status.variant)
    }
}

/// The newest release the daemon saw, and whether it is newer. No `latest` after a
/// check means the server has no release for this system; before any check it means
/// nobody asked yet.
pub fn latest_line(status: &UpdateStatus) -> String {
    match status.latest.as_deref() {
        None if status.checked_at.is_some() => t!("settings-update-latest-none"),
        None => t!("settings-update-latest-unchecked"),
        Some(latest) if status.available() => {
            t!("settings-update-latest-available", version = latest)
        }
        Some(latest) => t!("settings-update-latest-up-to-date", version = latest),
    }
}

/// When the server was last asked.
pub fn checked_line(status: &UpdateStatus, now: i64) -> String {
    match status.checked_at {
        Some(at) => t!("settings-update-checked-at", when = ago(at, now)),
        None => t!("settings-update-checked-never"),
    }
}

/// What the daemon is doing or did last, if it is worth a line.
pub fn phase_line(status: &UpdateStatus) -> Option<String> {
    match &status.phase {
        UpdatePhase::Idle => None,
        UpdatePhase::Checking => Some(t!("settings-update-phase-checking")),
        UpdatePhase::Installing => Some(t!("settings-update-phase-installing")),
        UpdatePhase::Installed { version } => {
            Some(t!("settings-update-phase-installed", version = version))
        }
        UpdatePhase::Failed { message } => {
            Some(t!("settings-update-phase-failed", message = message))
        }
    }
}

/// A check or an install is running.
pub fn busy(status: &UpdateStatus) -> bool {
    matches!(
        status.phase,
        UpdatePhase::Checking | UpdatePhase::Installing
    )
}

/// "Update now" works: a newer release exists, this binary can replace itself, and
/// nothing is running or already installed.
pub fn can_install(status: &UpdateStatus) -> bool {
    status.available()
        && status.can_auto
        && !busy(status)
        && !matches!(status.phase, UpdatePhase::Installed { .. })
}

/// Why "Update now" is not offered although a release is newer.
pub fn manual_hint(status: &UpdateStatus) -> Option<String> {
    (status.available()
        && !status.can_auto
        && !matches!(status.phase, UpdatePhase::Installed { .. }))
    .then(|| match &status.source {
        UpdateSource::Managed(_) | UpdateSource::PackageManager => {
            pled_harness_app::state::install_hint(&status.source)
        }
        UpdateSource::Shell | UpdateSource::PowerShell if status.variant == "dev" => {
            t!("settings-update-manual-hint-dev")
        }
        UpdateSource::Shell | UpdateSource::PowerShell => {
            t!("settings-update-manual-hint-readonly")
        }
    })
}

/// The top bar chip: `Update 1.2.0`, or `Restart · 1.2.0` once installed.
pub fn chip_label(status: &UpdateStatus) -> Option<String> {
    match &status.phase {
        UpdatePhase::Installed { version } => {
            Some(t!("settings-update-chip-restart", version = version))
        }
        UpdatePhase::Idle
        | UpdatePhase::Checking
        | UpdatePhase::Installing
        | UpdatePhase::Failed { .. } => {
            if status.available() {
                Some(t!(
                    "settings-update-chip-available",
                    version = status.latest.as_deref()?
                ))
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "settings_update_logic_tests.rs"]
mod settings_update_logic_tests;
