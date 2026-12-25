//! Length-prefixed binary framing for loopback TCP remote-control connections.
//!
//! Each frame is a 4-byte big-endian payload length (`1..=MAX_PAYLOAD`) followed by
//! that many raw bytes. Length `0` or `> MAX_PAYLOAD` is rejected before any payload
//! buffer is allocated so peers cannot stall or exhaust memory.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::RemoteError;

/// Largest payload carried in a single TCP frame, matching `pled_harness_relay_wire::MAX_PAYLOAD`.
pub const MAX_PAYLOAD: usize = crate::relay_wire::MAX_PAYLOAD;
/// Size of the big-endian length prefix.
pub const HEADER_LEN: usize = 4;

/// Reads one length-prefixed frame from `reader` with no idle timeout.
///
/// Returns `RemoteError::Closed` on clean EOF before the header, `RemoteError::Protocol`
/// if the declared length is `0` or exceeds [`MAX_PAYLOAD`], and `RemoteError::Io` for
/// truncated reads or other IO failures.
pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>, RemoteError> {
    let mut header = [0u8; HEADER_LEN];
    if let Err(err) = reader.read_exact(&mut header).await {
        return Err(if err.kind() == std::io::ErrorKind::UnexpectedEof {
            RemoteError::Closed("peer closed TCP connection".into())
        } else {
            RemoteError::io("read TCP frame header", err)
        });
    }
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > MAX_PAYLOAD {
        return Err(RemoteError::Protocol("invalid TCP frame length"));
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .await
        .map_err(|err| RemoteError::io("read TCP frame payload", err))?;
    Ok(payload)
}

/// Writes one length-prefixed frame to `writer` and flushes it.
///
/// Coalesces the 4-byte header and payload into one write so `TCP_NODELAY` sockets
/// do not split a frame across two tiny TCP segments.
pub async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
) -> Result<(), RemoteError> {
    let len = payload.len();
    if len == 0 || len > MAX_PAYLOAD {
        return Err(RemoteError::Protocol("invalid TCP frame length"));
    }
    let prefix =
        u32::try_from(len).map_err(|_| RemoteError::Protocol("invalid TCP frame length"))?;
    let mut buf = Vec::with_capacity(HEADER_LEN + len);
    buf.extend_from_slice(&prefix.to_be_bytes());
    buf.extend_from_slice(payload);
    writer
        .write_all(&buf)
        .await
        .map_err(|err| RemoteError::io("write TCP frame", err))?;
    writer
        .flush()
        .await
        .map_err(|err| RemoteError::io("flush TCP frame", err))?;
    Ok(())
}

#[cfg(test)]
#[path = "tcp_frame_tests.rs"]
mod tcp_frame_tests;
