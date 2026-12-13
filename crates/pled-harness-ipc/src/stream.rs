//! The connection types: thin wrappers that keep the platform types out of the API.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::sys;

/// One connection to a local socket.
#[derive(Debug)]
pub struct Stream(sys::Stream);

/// The reading half of a [`Stream`].
#[derive(Debug)]
pub struct ReadHalf(sys::ReadHalf);

/// The writing half of a [`Stream`].
#[derive(Debug)]
pub struct WriteHalf(sys::WriteHalf);

impl Stream {
    pub(crate) fn new(inner: sys::Stream) -> Self {
        Self(inner)
    }

    /// The process id of the other side, where the OS reports it.
    pub fn peer_pid(&self) -> Option<u32> {
        sys::peer_pid(&self.0)
    }

    /// Owned halves for a reader and a writer task.
    pub fn into_split(self) -> (ReadHalf, WriteHalf) {
        let (read, write) = sys::split(self.0);
        (ReadHalf(read), WriteHalf(write))
    }
}

#[cfg(unix)]
impl std::os::fd::AsFd for Stream {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.0.as_fd()
    }
}

macro_rules! forward_read {
    ($ty:ty) => {
        impl AsyncRead for $ty {
            fn poll_read(
                mut self: Pin<&mut Self>,
                cx: &mut Context<'_>,
                buf: &mut ReadBuf<'_>,
            ) -> Poll<io::Result<()>> {
                Pin::new(&mut self.0).poll_read(cx, buf)
            }
        }
    };
}

macro_rules! forward_write {
    ($ty:ty) => {
        impl AsyncWrite for $ty {
            fn poll_write(
                mut self: Pin<&mut Self>,
                cx: &mut Context<'_>,
                buf: &[u8],
            ) -> Poll<io::Result<usize>> {
                Pin::new(&mut self.0).poll_write(cx, buf)
            }

            fn poll_write_vectored(
                mut self: Pin<&mut Self>,
                cx: &mut Context<'_>,
                bufs: &[io::IoSlice<'_>],
            ) -> Poll<io::Result<usize>> {
                Pin::new(&mut self.0).poll_write_vectored(cx, bufs)
            }

            fn is_write_vectored(&self) -> bool {
                self.0.is_write_vectored()
            }

            fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
                Pin::new(&mut self.0).poll_flush(cx)
            }

            fn poll_shutdown(
                mut self: Pin<&mut Self>,
                cx: &mut Context<'_>,
            ) -> Poll<io::Result<()>> {
                Pin::new(&mut self.0).poll_shutdown(cx)
            }
        }
    };
}

forward_read!(Stream);
forward_read!(ReadHalf);
forward_write!(Stream);
forward_write!(WriteHalf);
