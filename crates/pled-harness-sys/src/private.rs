//! Files and directories only their owner may use.
//!
//! Unix: directories are `0700` and files `0600`, applied at creation so there is no window
//! in which another user could read the content.
//!
//! Windows: no extra ACL is set. Everything pled keeps private lives under the user profile
//! (`%APPDATA%`, `%LOCALAPPDATA%`, the per-user temp dir), whose default DACL already grants
//! access only to the owner, `SYSTEM` and `Administrators`; a freshly created file inherits it.
//! An explicit owner-only DACL would need `windows-sys` security descriptors for no gain over
//! that inheritance. If a private path is ever placed outside the profile, add the DACL here.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Creates `path` and missing parents; every directory this call creates is `0700` on Unix.
/// Existing directories keep their mode; use [`restrict_dir`] to tighten one.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Write-only options that create files as `0600` on Unix. The caller adds
/// `create`/`create_new`/`truncate`/`append`; the mode applies only to a file this open creates
/// (use [`restrict_file`] to tighten an existing one).
pub fn private_open_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Opens `path` for writing, creating it as `0600` or truncating the existing file.
pub fn open_private(path: &Path) -> io::Result<File> {
    private_open_options()
        .create(true)
        .truncate(true)
        .open(path)
}

/// Sets an existing directory to `0700` (no-op on Windows).
pub fn restrict_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// Sets an open file to `0600` (no-op on Windows).
pub fn restrict_file(file: &File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Ok(())
    }
}

/// Writes `bytes` to `path` through a sibling `<path>.tmp` and a rename, `0600` from the first
/// byte. The parent directory must exist. A failed write or rename removes the temp file.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let result = (|| {
        let mut file = open_private(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
#[path = "private_tests.rs"]
mod private_tests;
