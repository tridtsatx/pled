//! Named pipes through `interprocess`.

use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use interprocess::ConnectWaitMode;
use interprocess::os::windows::named_pipe::PipeListenerOptions;
use interprocess::os::windows::named_pipe::pipe_mode::Bytes;
use interprocess::os::windows::named_pipe::tokio::{DuplexPipeStream, PipeListener};
use interprocess::os::windows::security_descriptor::{
    AsSecurityDescriptorMutExt, SecurityDescriptor,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use widestring::u16cstr;
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
use windows_sys::Win32::Security::{GetLengthSid, GetTokenInformation, TOKEN_QUERY, TokenUser};
use windows_sys::Win32::System::Memory::{LMEM_FIXED, LocalAlloc};
use windows_sys::Win32::System::SystemServices::SE_TOKEN_USER;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// OW means the object's owner. An elevated token can default to Administrators, not the user.
pub(super) fn pipe_security() -> io::Result<SecurityDescriptor> {
    let mut descriptor = SecurityDescriptor::deserialize(u16cstr!("D:P(A;;GA;;;OW)(A;;GA;;;SY)"))?;
    let mut token = std::ptr::null_mut();
    let mut user = SE_TOKEN_USER::default();
    let mut bytes = 0;
    // SAFETY: SE_TOKEN_USER holds TOKEN_USER and its maximum inline SID. Keep it in place
    // until the SID is copied to the local heap required by SecurityDescriptor::set_owner.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let ok = GetTokenInformation(
            token,
            TokenUser,
            (&raw mut user).cast(),
            size_of_val(&user) as u32,
            &mut bytes,
        );
        let error = (ok == 0).then(io::Error::last_os_error);
        CloseHandle(token);
        if let Some(error) = error {
            return Err(error);
        }
        let sid = user.Anonymous1.User.Sid;
        let len = GetLengthSid(sid) as usize;
        let owner = LocalAlloc(LMEM_FIXED, len);
        if owner.is_null() {
            return Err(io::Error::last_os_error());
        }
        std::ptr::copy_nonoverlapping(sid.cast::<u8>(), owner.cast::<u8>(), len);
        if let Err(error) = descriptor.set_owner(owner, false) {
            LocalFree(owner);
            return Err(error);
        }
    }
    Ok(descriptor)
}

/// How long `connect` waits for a free pipe instance (`ERROR_PIPE_BUSY`). The listener makes
/// the next instance right after each accept, so a wait means a burst of clients; a listener
/// that stays busy this long is treated as not answering.
const BUSY_WAIT: Duration = Duration::from_secs(5);

/// Pipe buffer size hint in each direction, tokio's default for its own named pipes.
const BUFFER_BYTES: u32 = 64 * 1024;

/// What `CreateNamedPipeW` with `FILE_FLAG_FIRST_PIPE_INSTANCE` says when the name is taken.
const ERROR_ACCESS_DENIED: i32 = 5;

pub(crate) type Listener = PipeListener<Bytes, Bytes>;
pub(crate) type Stream = Pipe;
pub(crate) type ReadHalf = Pipe;
pub(crate) type WriteHalf = Pipe;

/// `pled-<user>-<FNV-1a of the path>`: stable across builds, so a client and a daemon of
/// different versions agree on it.
pub(crate) fn pipe_name(path: &Path) -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let hash = path
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("pled-{user}-{hash:016x}")
}

pub(crate) fn display(path: &Path) -> String {
    format!(r"\\.\pipe\{}", pipe_name(path))
}

/// The first instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so a name another
/// process (another daemon, or a squatter) already holds fails instead of being shared.
pub(crate) fn bind(path: &Path) -> io::Result<Listener> {
    PipeListenerOptions::new()
        .path(display(path))
        .security_descriptor(Some(pipe_security()?))
        .accept_remote(false)
        .input_buffer_size_hint(BUFFER_BYTES)
        .output_buffer_size_hint(BUFFER_BYTES)
        .create_tokio_duplex::<Bytes>()
        .map_err(|error| match error.raw_os_error() {
            Some(ERROR_ACCESS_DENIED) => io::Error::new(io::ErrorKind::AddrInUse, error),
            _ => error,
        })
}

pub(crate) async fn accept(listener: &Listener) -> io::Result<Pipe> {
    listener.accept().await.map(Pipe::new)
}

pub(crate) async fn connect(path: &Path) -> io::Result<Pipe> {
    DuplexPipeStream::<Bytes>::connect_by_path_with_wait_mode(
        display(path),
        ConnectWaitMode::Timeout(BUSY_WAIT),
    )
    .await
    .map(Pipe::new)
}

pub(crate) fn split(pipe: Pipe) -> (Pipe, Pipe) {
    (pipe.clone(), pipe)
}

pub(crate) fn peer_pid(pipe: &Pipe) -> Option<u32> {
    pipe.0.peer_process_id().ok()
}

/// One pipe connection, shared by its halves: a pipe cannot be closed one way only.
#[derive(Clone, Debug)]
pub(crate) struct Pipe(Arc<DuplexPipeStream<Bytes>>);

impl Pipe {
    fn new(stream: DuplexPipeStream<Bytes>) -> Self {
        Self(Arc::new(stream))
    }
}

impl AsyncRead for Pipe {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut &*self.0).poll_read(cx, buf)
    }
}

/// `flush` and `shutdown` do nothing, as in `interprocess`'s own local sockets: a write
/// lands in the pipe at once, and a pipe dropped before the peer read everything lingers in
/// `interprocess` until it has. The pipe's own `flush` would instead wait for the peer to
/// read, a blocking-pool round trip after every message.
impl AsyncWrite for Pipe {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut &*self.0).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
