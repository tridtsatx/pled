//! Settings › Sandbox: what the top section shows, built from the daemon's
//! [`SandboxStatus`] without any widget so it can be tested directly.

use pled_harness_app::sandbox_view::{
    ConsentList, consent_dismissed, consent_lists, degraded_line, network_line,
};
use pled_harness_types::SandboxStatus;

/// The consent prompt: exactly what an approval would grant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsentModel {
    pub project: String,
    pub file: String,
    pub sha256: String,
    pub lists: Vec<ConsentList>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxPageModel<'a> {
    /// `mode · network`.
    pub summary: String,
    pub degraded: Option<String>,
    pub consent: Option<ConsentModel>,
    /// The project file is approved and in force: offer Revoke.
    pub approved: bool,
    pub warnings: &'a [String],
}

/// `denied` is the sha the user already said no to (this view or `/sandbox deny`).
pub fn page_model<'a>(status: &'a SandboxStatus, denied: Option<&str>) -> SandboxPageModel<'a> {
    let consent = status
        .pending_consent
        .as_ref()
        .filter(|_| !consent_dismissed(status, denied))
        .map(|pending| ConsentModel {
            project: format!("{:?}", pending.project_root),
            file: format!("{:?}", pending.file),
            sha256: pending.sha256.clone(),
            lists: consent_lists(pending).collect(),
        });
    SandboxPageModel {
        summary: format!(
            "{} · {}",
            status.mode.as_str(),
            network_line(&status.network)
        ),
        degraded: status.degraded.as_ref().map(degraded_line),
        consent,
        approved: status.consent_approved,
        warnings: &status.warnings,
    }
}

#[cfg(test)]
#[path = "settings_sandbox_logic_tests.rs"]
mod settings_sandbox_logic_tests;
