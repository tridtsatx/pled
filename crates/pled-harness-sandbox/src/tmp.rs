//! The session's private tmp dir: where `TMPDIR`/`TMP`/`TEMP` point inside the
//! sandbox, and the only world-writable-looking place a command gets.
//!
//! `<base>/<session id>`, mode 0700 under a 0700 base. Not `/tmp`: another
//! process (or session) must not be able to plant or read files there. The
//! caller creates it before spawning anything and removes it when the session
//! ends; a crash leaves it for the next start to sweep (age-based, caller's job).

use std::path::{Path, PathBuf};

/// Longest session id kept in the dir name.
const MAX_ID_CHARS: usize = 64;

/// `<base>/<session id>`, the id reduced to `[A-Za-z0-9_-]` so it can never
/// be a path of its own.
pub fn private_tmp_path(base: &Path, session_id: &str) -> PathBuf {
    let name: String = session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(MAX_ID_CHARS)
        .collect();
    base.join(if name.is_empty() { "session" } else { &name })
}

/// Create `dir` with mode 0700, and its parent too when that does not exist yet
/// (an existing parent is not ours to chmod). Idempotent.
pub fn create_private_tmp(dir: &Path) -> std::io::Result<()> {
    if let Some(base) = dir.parent().filter(|base| !base.exists()) {
        std::fs::create_dir_all(base)?;
        set_private(base)?;
    }
    match std::fs::create_dir(dir) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    set_private(dir)
}

/// Remove `dir` and everything in it; a missing dir is fine.
pub fn remove_private_tmp(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

fn set_private(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

#[cfg(test)]
#[path = "tmp_tests.rs"]
mod tmp_tests;
