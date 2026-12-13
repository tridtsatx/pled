//! Not Windows: nothing to install into.

use std::path::{Path, PathBuf};

use crate::InstallerError;

pub fn run_pled(
    _exe: &Path,
    _args: &[&str],
    _check_dir: Option<&Path>,
) -> Result<Vec<u8>, InstallerError> {
    Err(InstallerError::Unsupported)
}

pub fn launch(_exe: &Path) -> Result<(), InstallerError> {
    Err(InstallerError::Unsupported)
}

pub fn installed_dir() -> Option<PathBuf> {
    None
}
