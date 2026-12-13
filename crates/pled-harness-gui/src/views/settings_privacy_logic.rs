//! Settings › Privacy: what the page says about telemetry. Pure functions of the daemon's
//! [`TelemetryStatus`] and the clock, so they are tested without a window.

use pled_harness_i18n::t;
use pled_harness_types::TelemetryStatus;

use super::settings_remote_logic::ago;

/// The id as the page shows it: the whole thing, it is what the user copies.
pub fn id_line(status: &TelemetryStatus) -> String {
    match (&status.id, status.enabled) {
        (Some(id), _) => id.clone(),
        (None, true) => t!("settings-privacy-id-making"),
        (None, false) => t!("settings-privacy-id-none"),
    }
}

/// When the server last took a report.
pub fn last_sent_line(status: &TelemetryStatus, now: i64) -> String {
    match status.last_sent {
        Some(at) => t!(
            "settings-privacy-last-sent",
            when = ago(i64::try_from(at).unwrap_or(i64::MAX), now)
        ),
        None if status.enabled => t!("settings-privacy-no-report-yet"),
        None => t!("settings-privacy-nothing-sent"),
    }
}

/// Whether "Delete my data" and "New id" have an id to act on.
pub fn has_id(status: &TelemetryStatus) -> bool {
    status.id.is_some()
}

#[cfg(test)]
#[path = "settings_privacy_logic_tests.rs"]
mod settings_privacy_logic_tests;
