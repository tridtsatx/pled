//! What a connection runs over: a local socket (the local daemon) or any duplex stream a
//! caller-supplied [`Connector`] opens (a remote link). Halves are boxed so the handshake,
//! reader and writer code is one path for both.

use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use pled_harness_ipc::{self as ipc, Endpoint};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};

pub(crate) type Reader = BufReader<Box<dyn AsyncRead + Send + Unpin>>;
pub(crate) type Writer = Box<dyn AsyncWrite + Send + Unpin>;

pub(crate) fn halves(
    read: impl AsyncRead + Send + Unpin + 'static,
    write: impl AsyncWrite + Send + Unpin + 'static,
) -> (Reader, Writer) {
    (BufReader::new(Box::new(read)), Box::new(write))
}

pub(crate) fn split_stream<S>(stream: S) -> (Reader, Writer)
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let (read, write) = tokio::io::split(stream);
    halves(read, write)
}

type Dialer =
    dyn Fn() -> Pin<Box<dyn Future<Output = io::Result<(Reader, Writer)>> + Send>> + Send + Sync;

/// Opens a new stream to the daemon whenever the client has to reconnect. The stream
/// must carry the daemon's NDJSON protocol from the start (the client sends `Hello`).
///
/// An error keeps the client retrying with backoff, except `io::ErrorKind::PermissionDenied`:
/// that says the other end answered and refuses this client (a device the host no longer
/// lists), so the client ends with a terminal `Disconnected` carrying the error's text
/// instead of knocking forever.
#[derive(Clone)]
pub struct Connector(Arc<Dialer>);

impl Connector {
    pub fn new<F, Fut, S>(open: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = io::Result<S>> + Send + 'static,
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        Self(Arc::new(move || {
            let opening = open();
            Box::pin(async move { opening.await.map(split_stream) })
        }))
    }
}

impl std::fmt::Debug for Connector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Connector")
    }
}

/// How the supervisor gets a new connection. Only `Socket` is the local daemon: it alone
/// may be replaced, respawned or version-reconciled.
pub(crate) enum Dial {
    Socket(PathBuf),
    Remote(Connector),
}

impl Dial {
    pub(crate) async fn open(&self) -> io::Result<(Reader, Writer)> {
        match self {
            Self::Socket(path) => {
                let (read, write) = ipc::connect(&Endpoint::new(path)).await?.into_split();
                Ok(halves(read, write))
            }
            Self::Remote(connector) => (connector.0)().await,
        }
    }

    /// Whether a failed `open` is the other end refusing this client for good (a
    /// [`Connector`] reported `PermissionDenied`), not a link that is merely down. A local
    /// socket that cannot be opened is always worth another try: the daemon may come back.
    pub(crate) fn refused(&self, error: &io::Error) -> bool {
        matches!(self, Self::Remote(_)) && error.kind() == io::ErrorKind::PermissionDenied
    }

    pub(crate) fn socket(&self) -> Option<&std::path::Path> {
        match self {
            Self::Socket(path) => Some(path),
            Self::Remote(_) => None,
        }
    }
}
