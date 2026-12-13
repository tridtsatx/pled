//! Backpressure for the phone's single event forwarder. Stopping only EventReceiver would
//! leave the client reading until its upstream queue overflowed and disconnected.

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};

#[derive(Clone, Default)]
pub struct ReadGate(Arc<Mutex<Option<Waker>>>);

impl ReadGate {
    /// Pause the current stream (and any redial) until the sole forwarder has capacity.
    pub fn pause(&self) -> impl Drop + '_ {
        struct Pause<'a>(&'a Mutex<Option<Waker>>);
        impl Drop for Pause<'_> {
            fn drop(&mut self) {
                let wake = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(wake) = wake {
                    wake.wake();
                }
            }
        }
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Waker::noop().clone());
        Pause(&self.0)
    }

    pub(crate) fn wrap(&self, stream: DuplexStream) -> Gated {
        Gated {
            stream,
            gate: self.clone(),
        }
    }
}

pub(crate) struct Gated {
    stream: DuplexStream,
    gate: ReadGate,
}

impl AsyncRead for Gated {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Some(wake) = self
            .gate
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            wake.clone_from(cx.waker());
            return Poll::Pending;
        }
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Gated {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod flow_tests;
