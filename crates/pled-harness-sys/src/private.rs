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
#[cfg(unix)]
use std::io::Read;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Creates `path` and missing parents; every directory this call creates is `0700` on Unix.
/// Existing directories keep their mode; use [`restrict_dir`] to tighten one.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Write-only options that create files as `0600` and refuse symlinks (`O_NOFOLLOW`) on Unix.
/// The caller adds `create`/`create_new`/`truncate`/`append`; the mode applies only to a file
/// this open creates (use [`restrict_file`] to tighten an existing one).
pub fn private_open_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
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

const TEMP_CREATE_ATTEMPTS: usize = 8;

fn random_suffix() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    #[cfg(unix)]
    {
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    }
    #[cfg(not(unix))]
    {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut h1 = RandomState::new().build_hasher();
        h1.write_u32(std::process::id());
        h1.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        let mut h2 = RandomState::new().build_hasher();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        h2.write_u128(nanos);
        bytes[..8].copy_from_slice(&h1.finish().to_le_bytes());
        bytes[8..].copy_from_slice(&h2.finish().to_le_bytes());
    }
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    Ok(out)
}

fn temp_sibling(path: &Path, suffix: &str) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    parent.join(format!(".{name}.{suffix}.tmp"))
}

/// Writes `bytes` to `path` through a random sibling temp file created exclusively with
/// `create_new(true)` (mode `0600` and `O_NOFOLLOW` on Unix) and a rename. The parent
/// directory must exist. A failed write or rename removes the temp file.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut last_err = None;
    let mut opened = None;
    for _ in 0..TEMP_CREATE_ATTEMPTS {
        let tmp = temp_sibling(path, &random_suffix()?);
        match private_open_options().create_new(true).open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                last_err = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(last_err.unwrap_or_else(|| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not allocate unique temp file",
            )
        }));
    };
    let result = (|| {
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
