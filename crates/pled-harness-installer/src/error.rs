//! What can stop an install or an uninstall, in words for the person running it.

use std::path::PathBuf;

use pled_harness_i18n::t;

#[derive(Debug, thiserror::Error)]
pub enum InstallerError {
    /// Listing, download, checksum or the `--version` check (`pled-harness-update`, whose
    /// messages are English like the rest of the CLI's update errors).
    #[error(transparent)]
    Update(#[from] pled_harness_update::UpdateError),
    #[error("{}", t!("installer-error-no-build", variant = .variant.as_str(), base = .base.as_str()))]
    NoBuild { variant: String, base: String },
    #[error("{}", t!("installer-error-base", base = .0.as_str()))]
    BadBase(String),
    #[error("{}", t!("installer-error-client", error = .0.as_str()))]
    Client(String),
    #[error("{}", t!("installer-error-write", path = .path.display().to_string(), error = .source.to_string()))]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// `pled.exe` did not start.
    #[error("{}", t!("installer-error-run", path = .path.display().to_string(), error = .source.to_string()))]
    Run {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// `pled.exe windows-integration` failed; `output` is what it said.
    #[error("{}", t!("installer-error-integration", status = .status.as_str(), output = .output.as_str()))]
    Integration { status: String, output: String },
    #[error("{}", t!("installer-error-not-installed", dir = .0.display().to_string()))]
    NotInstalled(PathBuf),
    #[error("{}", t!("installer-error-foreign-exe", path = .0.display().to_string()))]
    ForeignExe(PathBuf),
    #[error("{}", t!("installer-error-inspect", path = .path.display().to_string(), error = .source.to_string()))]
    Inspect {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{}", t!("installer-error-unsafe-uninstall"))]
    UnsafeUninstall,
    #[error("{}", t!("installer-error-no-home"))]
    NoHome,
    #[error("{}", t!("installer-error-task", error = .0.as_str()))]
    Task(String),
    #[error("{}", t!("installer-error-unsupported"))]
    Unsupported,
}

impl InstallerError {
    pub(crate) fn write(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Write {
            path: path.into(),
            source,
        }
    }
}
