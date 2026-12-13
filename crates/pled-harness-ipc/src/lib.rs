//! Local sockets behind one API: Unix domain sockets on Unix, named pipes on Windows.
//!
//! An [`Endpoint`] is made from the socket path. On Unix that path is the socket file; on
//! Windows it only names the pipe, `\\.\pipe\pled-<user>-<hash of the path>`, so two users
//! or two `PLED_HOME` trees never share one. [`bind`] makes a listener, [`connect`] a
//! client [`Stream`]: tokio `AsyncRead + AsyncWrite`, split into owned halves, with the
//! peer's process id where the OS reports it.
//!
//! Unix runs on tokio's own sockets, so `shutdown` half-closes and a dropped write half
//! sends EOF exactly as before. Named pipes have no half-close: `shutdown` and `flush`
//! succeed without effect, and the peer sees EOF once the whole stream (both halves) is
//! dropped; data written before that is still delivered.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

mod stream;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
use windows as sys;

pub use stream::{ReadHalf, Stream, WriteHalf};

/// The address of one local socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    path: PathBuf,
}

impl Endpoint {
    /// The endpoint for a socket path (on Windows, the path the pipe name derives from).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// What the OS listens on: the socket path on Unix, the pipe path on Windows.
impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&sys::display(&self.path), f)
    }
}

/// A listening local socket.
#[derive(Debug)]
pub struct Listener {
    inner: sys::Listener,
}

/// Listens on `endpoint`. A live listener already there is `AddrInUse`.
///
/// Unix: a stale socket file (nobody accepts on it) is replaced, and the new socket is
/// made `0600`. Windows: the pipe allows only its owner and SYSTEM, and refuses remote
/// clients.
pub fn bind(endpoint: &Endpoint) -> io::Result<Listener> {
    sys::bind(&endpoint.path).map(|inner| Listener { inner })
}

/// A separate local pipe for one restricted launch, never the daemon listener.
#[cfg(windows)]
pub fn bind_launch(endpoint: &Endpoint, capability: [u32; 4]) -> io::Result<Listener> {
    sys::bind_launch(&endpoint.path, capability).map(|inner| Listener { inner })
}

impl Listener {
    /// The next client.
    pub async fn accept(&self) -> io::Result<Stream> {
        sys::accept(&self.inner).await.map(Stream::new)
    }
}

/// Connects to `endpoint`. Nobody listening is an error at once; on Windows a listener
/// whose pipe instances are all taken is waited for, a few seconds at most.
pub async fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    sys::connect(&endpoint.path).await.map(Stream::new)
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod lib_tests;
