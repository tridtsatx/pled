//! Unix socket path limits. `sun_path` is 108 bytes on Linux but 104 on macOS and the BSDs,
//! and macOS `$TMPDIR` alone is about 50 bytes, so a socket path may not fit where it
//! would be put naturally. [`fit_socket_path`] moves such a socket into a short private
//! directory; [`check_socket_path`] gives the clear error for a path that cannot be moved
//! (an explicit `--socket`).
//!
//! Windows names its local sockets as named pipes, which have no path length limit: the
//! path-based helpers exist only on Unix.

use std::path::{Path, PathBuf};

/// Longest socket path `bind(2)` accepts, in bytes, not counting the terminating NUL.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub const MAX_SOCKET_PATH_BYTES: usize = 107;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub const MAX_SOCKET_PATH_BYTES: usize = 103;

#[derive(Debug, thiserror::Error)]
#[error("{}", pled_harness_i18n::t!("config-socket-length", path = .path.display().to_string(), len = .len.to_string(), max = .max.to_string()))]
pub struct SocketPathTooLong {
    pub path: PathBuf,
    pub len: usize,
    pub max: usize,
}

/// Ok when `path` can be bound as a Unix socket; always Ok on Windows (named pipes).
pub fn check_socket_path(path: &Path) -> Result<(), SocketPathTooLong> {
    #[cfg(unix)]
    {
        check_with(path, MAX_SOCKET_PATH_BYTES)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(unix)]
fn check_with(path: &Path, max: usize) -> Result<(), SocketPathTooLong> {
    let len = path.as_os_str().as_encoded_bytes().len();
    if len <= max {
        return Ok(());
    }
    Err(SocketPathTooLong {
        path: path.to_path_buf(),
        len,
        max,
    })
}

/// The real uid.
#[cfg(unix)]
pub(crate) fn current_uid() -> u32 {
    // SAFETY: `getuid` has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

/// `$TMPDIR/pled-<uid>` when absolute and short enough for a hashed socket path,
/// else `/tmp/pled-<uid>`: short enough for any socket, private once created `0700`.
#[cfg(unix)]
pub fn short_private_dir() -> PathBuf {
    short_private_dir_from(
        std::env::var_os("TMPDIR"),
        current_uid(),
        MAX_SOCKET_PATH_BYTES,
    )
}

#[cfg(unix)]
fn short_private_dir_from(
    tmpdir: Option<std::ffi::OsString>,
    uid: u32,
    max_socket_bytes: usize,
) -> PathBuf {
    if let Some(dir) = tmpdir.map(PathBuf::from).filter(|dir| dir.is_absolute()) {
        let candidate = dir.join(format!("pled-{uid}"));
        let probe = candidate.join("0000000000000000.sock");
        if check_with(&probe, max_socket_bytes).is_ok() {
            return candidate;
        }
    }
    PathBuf::from(format!("/tmp/pled-{uid}"))
}

/// `preferred` when it fits, else a socket in [`short_private_dir`] named after a stable hash
/// of `preferred`, so every process that asks for the same `preferred` gets the same path
/// and different runtime dirs do not collide.
#[cfg(unix)]
pub fn fit_socket_path(preferred: PathBuf) -> PathBuf {
    fit_with(preferred, &short_private_dir(), MAX_SOCKET_PATH_BYTES)
}

#[cfg(unix)]
fn fit_with(preferred: PathBuf, short_dir: &Path, max: usize) -> PathBuf {
    if check_with(&preferred, max).is_ok() {
        return preferred;
    }
    let hash = fnv1a(preferred.as_os_str().as_encoded_bytes());
    short_dir.join(format!("{hash:016x}.sock"))
}

/// FNV-1a, 64 bit: stable across Rust versions and builds (client and daemon may differ).
#[cfg(unix)]
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
#[path = "socket_tests.rs"]
mod socket_tests;
