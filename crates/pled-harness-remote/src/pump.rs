//! Moves a session's bytes between a plaintext stream and encrypted frames. The host
//! (one pump per device slot) and the device client use the same one.
//!
//! The two directions are independent futures of one task, so a consumer that stops
//! reading its stream cannot stall what it is sending, and the other way round: no
//! cycle can form between the daemon's reader and writer through this pump.

use std::sync::{Mutex, MutexGuard};

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::error::RemoteError;
use crate::noise::{Kind, Received, Transport};

/// Bytes read from the stream per message (well under the Noise limit: latency).
const READ_BUF: usize = 32 * 1024;

/// The transport, for the duration of one seal or open (never held across an await).
fn held(transport: &Mutex<Transport>) -> MutexGuard<'_, Transport> {
    transport
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Why a session's pump stopped.
#[derive(Debug)]
pub enum End {
    /// Told to stop (revoked, remote control turned off, daemon shutting down).
    Cancelled,
    /// The peer ended the session; its reason.
    PeerClosed(String),
    /// The consumer closed its end of the stream.
    StreamClosed,
    /// The link to the relay (or the slot's channel) is gone.
    LinkLost,
    /// A message failed to decrypt or was malformed.
    Failed(RemoteError),
}

impl std::fmt::Display for End {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("stopped"),
            Self::PeerClosed(reason) if reason.is_empty() => f.write_str("the peer closed it"),
            Self::PeerClosed(reason) => write!(f, "the peer closed it: {reason}"),
            Self::StreamClosed => f.write_str("the connection ended"),
            Self::LinkLost => f.write_str("the relay link was lost"),
            Self::Failed(error) => write!(f, "{error}"),
        }
    }
}

/// Runs until either side ends the session; sends a `Close` frame when this side ended it.
///
/// `stream` is the pump's end of the plaintext duplex; `inbound` yields the peer's
/// encrypted frames, `outbound` takes ours.
pub async fn run(
    transport: Transport,
    stream: DuplexStream,
    mut inbound: mpsc::Receiver<Vec<u8>>,
    outbound: mpsc::Sender<Vec<u8>>,
    cancel: CancellationToken,
) -> End {
    let transport = Mutex::new(transport);
    let (mut reader, mut writer) = tokio::io::split(stream);

    let receive = async {
        loop {
            let Some(frame) = inbound.recv().await else {
                return End::LinkLost;
            };
            let received = held(&transport).open(&frame);
            match received {
                Ok(Received::Data(bytes)) => {
                    if writer.write_all(&bytes).await.is_err() {
                        return End::StreamClosed;
                    }
                }
                Ok(Received::Close(reason)) => return End::PeerClosed(reason),
                Ok(Received::Paired | Received::Ready | Received::Rekeyed) => {}
                Err(error) => return End::Failed(error.into()),
            }
        }
    };

    let send = async {
        let mut buf = vec![0u8; READ_BUF];
        loop {
            let read = match reader.read(&mut buf).await {
                Ok(0) | Err(_) => return End::StreamClosed,
                Ok(read) => read,
            };
            let frames = held(&transport).seal_stream(&buf[..read]);
            match frames {
                Ok(frames) => {
                    for frame in frames {
                        if outbound.send(frame).await.is_err() {
                            return End::LinkLost;
                        }
                    }
                }
                Err(error) => return End::Failed(error.into()),
            }
        }
    };

    let end = tokio::select! {
        biased;
        () = cancel.cancelled() => End::Cancelled,
        end = receive => end,
        end = send => end,
    };

    // Tell the peer why, unless it is the one that ended things or the link is gone.
    let reason = match &end {
        End::Cancelled => Some("stopped by the host"),
        End::StreamClosed => Some("connection closed"),
        End::Failed(_) => Some("protocol error"),
        End::PeerClosed(_) | End::LinkLost => None,
    };
    if let Some(reason) = reason {
        let frame = held(&transport).seal_control(Kind::Close, reason);
        if let Ok(frame) = frame {
            let _ = outbound.try_send(frame);
        }
    }
    end
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod pump_tests;
