//! Small private files: the host key, the device list, a device's own identity.
//! Written through a temp file and renamed, owner-only (0600 on Unix) from the first byte.

use std::path::Path;

use crate::error::RemoteError;

/// Writes `bytes` to `path` atomically with mode 0600 (parent directories are created
/// with mode 0700).
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<(), RemoteError> {
    let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty());
    if let Some(dir) = dir {
        create_private_dir(dir)?;
    }
    pled_harness_sys::write_private_atomic(path, bytes)
        .map_err(|source| RemoteError::io(format!("write {}", path.display()), source))
}

fn create_private_dir(dir: &Path) -> Result<(), RemoteError> {
    pled_harness_sys::create_private_dir(dir)
        .map_err(|source| RemoteError::io(format!("create {}", dir.display()), source))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir)
            .map_err(|source| RemoteError::io(format!("stat {}", dir.display()), source))?
            .permissions()
            .mode();
        if mode & 0o077 == 0 {
            return Ok(());
        }
    }
    pled_harness_sys::restrict_dir(dir)
        .map_err(|source| RemoteError::io(format!("restrict {}", dir.display()), source))
}

/// The file's bytes, `None` when it does not exist.
pub(crate) fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, RemoteError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(RemoteError::io(format!("read {}", path.display()), source)),
    }
}
