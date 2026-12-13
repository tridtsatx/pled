//! What both clients show about a session's sandbox.

use pled_harness_i18n::t;
use pled_harness_types::{
    NetworkPolicy, SandboxConsentRequest, SandboxDegraded, SandboxMode, SandboxStatus,
};

pub fn network_line(network: &NetworkPolicy) -> String {
    match network {
        NetworkPolicy::Full => t!("sandbox-network-on"),
        NetworkPolicy::Blocked => t!("sandbox-network-off"),
        NetworkPolicy::Allowlist(hosts) => t!("sandbox-network-limited", count = hosts.len()),
    }
}

pub fn degraded_line(degraded: &SandboxDegraded) -> String {
    if degraded.commands_refused {
        t!("sandbox-degraded-strict", reason = &degraded.reason)
    } else {
        t!("sandbox-degraded-default", reason = &degraded.reason)
    }
}

/// Whether the consent prompt for this status is hidden by the user's "deny".
pub fn consent_dismissed(status: &SandboxStatus, dismissed: Option<&str>) -> bool {
    match (&status.pending_consent, dismissed) {
        (Some(pending), Some(sha)) => pending.sha256 == sha,
        (Some(_) | None, _) => false,
    }
}

/// A denied consent prompt stays out of the footer; degraded and warnings do not.
pub fn notice_line(status: &SandboxStatus, dismissed: Option<&str>) -> Option<String> {
    if status.mode == SandboxMode::Off {
        return None;
    }
    if status.pending_consent.is_some() && !consent_dismissed(status, dismissed) {
        return Some(t!("sandbox-consent-notice"));
    }
    if let Some(degraded) = &status.degraded {
        return Some(degraded_line(degraded));
    }
    match status.warnings.len() {
        0 => None,
        n => Some(t!("sandbox-warning-notice", count = n)),
    }
}

/// The same complete, ordered grant lists in the transcript and Settings.
/// Quote paths to distinguish whitespace, escapes and embedded control characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsentList {
    pub title: String,
    pub rows: Vec<String>,
}

pub fn consent_lists(pending: &SandboxConsentRequest) -> impl Iterator<Item = ConsentList> {
    let paths = |paths: &[std::path::PathBuf]| paths.iter().map(|p| format!("{p:?}")).collect();
    [
        ConsentList {
            title: t!("sandbox-read"),
            rows: paths(&pending.allow_read),
        },
        ConsentList {
            title: t!("sandbox-write"),
            rows: paths(&pending.allow_write),
        },
        ConsentList {
            title: t!("sandbox-hosts"),
            rows: pending.network_allow.clone(),
        },
    ]
    .into_iter()
    .filter(|list| !list.rows.is_empty())
}

pub fn status_lines(status: &SandboxStatus) -> Vec<String> {
    let mut lines = vec![t!(
        "sandbox-status",
        mode = status.mode.as_str(),
        network = network_line(&status.network),
        root = format!("{:?}", status.project_root)
    )];
    if let Some(degraded) = &status.degraded {
        lines.push(degraded_line(degraded));
    }
    lines.extend(
        status
            .warnings
            .iter()
            .map(|w| t!("sandbox-warning", warning = w)),
    );
    if let Some(pending) = &status.pending_consent {
        lines.push(t!("sandbox-pending", file = format!("{:?}", pending.file)));
        for list in consent_lists(pending) {
            lines.push(list.title);
            lines.extend(list.rows);
        }
        lines.push(t!("sandbox-confirm", sha = &pending.sha256));
    } else if status.consent_approved {
        lines.push(t!("sandbox-approved"));
    }
    lines
}

#[cfg(test)]
#[path = "sandbox_view_tests.rs"]
mod sandbox_view_tests;
