//! Unix domain sockets: tokio's, unchanged.

use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};

pub(crate) type Listener = UnixListener;
pub(crate) type Stream = UnixStream;
pub(crate) type ReadHalf = OwnedReadHalf;
pub(crate) type WriteHalf = OwnedWriteHalf;

pub(crate) fn display(path: &Path) -> std::path::Display<'_> {
    path.display()
}

/// A socket file someone accepts on is `AddrInUse`; one nobody accepts on is left by a dead
/// listener and replaced. Nobody else can connect before the socket is `0600`: it is bound
/// inside a fresh `0700` staging directory beside `path` (the socket listens from `bind` on,
/// so a predictable name in a shared directory would still be an open window), narrowed, then
/// renamed over `path` (atomic, so a stale file is replaced in the same step).
///
/// The probe is still needed: `rename` replaces a live socket as readily as a dead one. Two
/// binders racing between probe and rename is the caller's to exclude (the daemon holds its
/// instance lock).
pub(crate) fn bind(path: &Path) -> io::Result<UnixListener> {
    use std::os::unix::fs::DirBuilderExt as _;

    if std::fs::symlink_metadata(path).is_ok()
        && std::os::unix::net::UnixStream::connect(path).is_ok()
    {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("a listener answers on {}", path.display()),
        ));
    }
    let staging = staging_dir(path);
    let temp = staging.join("s");
    // Left by a process that died with the same pid; a failed removal surfaces as the
    // create error below.
    let _ = std::fs::remove_file(&temp);
    let _ = std::fs::remove_dir(&staging);
    std::fs::DirBuilder::new().mode(0o700).create(&staging)?;
    let bound = (|| {
        let listener = UnixListener::bind(&temp)?;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
        std::fs::rename(&temp, path)?;
        Ok(listener)
    })();
    // After a successful rename only the empty directory is left.
    let _ = std::fs::remove_file(&temp);
    let _ = std::fs::remove_dir(&staging);
    bound
}

/// `.<pid>-<n>` (hex) beside `path`, unique per process and per call. With the `/s` socket
/// inside it is no longer than `daemon.sock`, so a `path` that just fits `sun_path` still
/// leaves room for it.
fn staging_dir(path: &Path) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        ".{:x}-{:x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    path.with_file_name(name)
}

pub(crate) async fn accept(listener: &UnixListener) -> io::Result<UnixStream> {
    listener.accept().await.map(|(stream, _)| stream)
}

pub(crate) async fn connect(path: &Path) -> io::Result<UnixStream> {
    UnixStream::connect(path).await
}

pub(crate) fn split(stream: UnixStream) -> (OwnedReadHalf, OwnedWriteHalf) {
    stream.into_split()
}

pub(crate) fn peer_pid(stream: &UnixStream) -> Option<u32> {
    let pid = stream.peer_cred().ok()?.pid()?;
    u32::try_from(pid).ok()
}
