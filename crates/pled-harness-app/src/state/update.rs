//! Manual update hints for the GUI.

use pled_harness_i18n::t;
use pled_harness_types::UpdateSource;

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
