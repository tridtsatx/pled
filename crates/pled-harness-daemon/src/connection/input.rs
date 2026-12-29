//! Bounded NDJSON input and the initial protocol handshake.

use std::time::Duration;

use pled_harness_types::{AttachEnvelope, ClientHello, PROTOCOL_VERSION, Reply, Request};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio_util::sync::CancellationToken;

use super::{MAX_NDJSON_LINE, ServerControl, wire::WireSender};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(super) enum InputLineError {
    Closed,
    Overflow,
    Io,
}

enum HandshakeRead {
    Line,
    Closed,
    Overflow,
    TimedOut,
    Cancelled,
    WriterStopped,
}

pub(super) async fn read_input_line<R>(
    reader: &mut R,
    line: &mut Vec<u8>,
) -> Result<(), InputLineError>
where
    R: AsyncBufRead + Unpin,
{
    line.clear();
    loop {
        let (consumed, done, overflow) = {
            let available = reader.fill_buf().await.map_err(|_| InputLineError::Io)?;
            if available.is_empty() {
                return if line.is_empty() {
                    Err(InputLineError::Closed)
                } else {
                    Ok(())
                };
            }
            match available.iter().position(|&byte| byte == b'\n') {
                Some(index) => {
                    if line.len().saturating_add(index) > MAX_NDJSON_LINE {
                        (index + 1, true, true)
                    } else {
                        line.extend_from_slice(&available[..=index]);
                        (index + 1, true, false)
                    }
                }
                None => {
                    let count = available.len();
                    if line.len().saturating_add(count) > MAX_NDJSON_LINE {
                        (count, true, true)
                    } else {
                        line.extend_from_slice(available);
                        (count, false, false)
                    }
                }
            }
        };
        reader.consume(consumed);
        if overflow {
            return Err(InputLineError::Overflow);
        }
        if done {
            return Ok(());
        }
    }
}

fn line_overflow_message() -> String {
    format!("NDJSON line too long: exceeds {MAX_NDJSON_LINE} bytes")
}

async fn read_handshake_line<R>(
    reader: &mut R,
    line: &mut Vec<u8>,
    shutdown: &CancellationToken,
    writer_finished: &CancellationToken,
) -> HandshakeRead
where
    R: AsyncBufRead + Unpin,
{
    tokio::select! {
        biased;
        _ = shutdown.cancelled() => HandshakeRead::Cancelled,
        _ = writer_finished.cancelled() => HandshakeRead::WriterStopped,
        result = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_input_line(reader, line)) => {
            match result {
                Ok(Ok(())) => HandshakeRead::Line,
                Ok(Err(InputLineError::Overflow)) => HandshakeRead::Overflow,
                Ok(Err(InputLineError::Closed | InputLineError::Io)) => HandshakeRead::Closed,
                Err(_) => HandshakeRead::TimedOut,
            }
        }
    }
}

/// Best-effort `id` of an envelope that failed to parse (0 when absent).
fn request_id(line: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|v| v.get("id").and_then(serde_json::Value::as_u64))
        .unwrap_or(0)
}

/// Handle a completed read outside the select so a protocol reply cannot be cancelled
/// by another ready branch. Blank lines and rejected requests leave the stream usable.
pub(super) async fn decode_request(
    read: Result<(), InputLineError>,
    line: &[u8],
    wire: &WireSender,
) -> Result<Option<AttachEnvelope>, InputLineError> {
    if let Err(InputLineError::Overflow) = read {
        log::warn!("protocol error: input line exceeds size limit");
        let _ = wire
            .send_reply(
                0,
                Reply::Error {
                    message: line_overflow_message(),
                },
            )
            .await;
    }
    read?;
    if line.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    match serde_json::from_slice::<AttachEnvelope>(line) {
        Ok(envelope) => {
            if let Err(error) = envelope.validate() {
                let id = envelope.envelope.id;
                log::warn!("protocol error: request failed validation: {error}");
                let reply = Reply::Error {
                    message: error.to_string(),
                };
                return if wire.send_reply(id, reply).await {
                    Ok(None)
                } else {
                    Err(InputLineError::Io)
                };
            }
            Ok(Some(envelope))
        }
        Err(error) => {
            // Answer requests from a newer client by id so the caller does not wait forever.
            let id = std::str::from_utf8(line).map(request_id).unwrap_or(0);
            log::warn!("protocol error: invalid JSON envelope: {error}");
            let reply = Reply::Error {
                message: format!("invalid JSON envelope: {error}"),
            };
            if wire.send_reply(id, reply).await {
                Ok(None)
            } else {
                Err(InputLineError::Io)
            }
        }
    }
}

pub(super) async fn handshake<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    input: &mut Vec<u8>,
    control: &ServerControl,
    writer_finished: &CancellationToken,
    wire: &WireSender,
    is_remote: bool,
) -> Option<ClientHello> {
    match read_handshake_line(reader, input, &control.shutdown, writer_finished).await {
        HandshakeRead::Line => {}
        HandshakeRead::Closed | HandshakeRead::Cancelled => {
            return None;
        }
        HandshakeRead::WriterStopped => {
            log::warn!("client disconnected before handshake: wire writer stopped");
            return None;
        }
        HandshakeRead::Overflow => {
            log::warn!("protocol error: handshake line exceeds size limit");
            let _ = wire
                .send_reply(
                    0,
                    Reply::Error {
                        message: line_overflow_message(),
                    },
                )
                .await;
            return None;
        }
        HandshakeRead::TimedOut => {
            log::warn!("protocol error: handshake timed out");
            let _ = wire
                .send_reply(
                    0,
                    Reply::Error {
                        message: format!(
                            "handshake timed out after {}ms",
                            HANDSHAKE_TIMEOUT.as_millis()
                        ),
                    },
                )
                .await;
            return None;
        }
    }
    let envelope = match serde_json::from_slice::<AttachEnvelope>(input) {
        Ok(envelope) => envelope,
        Err(error) => {
            log::warn!("protocol error: invalid first line JSON envelope: {error}");
            let _ = wire
                .send_reply(
                    0,
                    Reply::Error {
                        message: format!("invalid JSON envelope: {error}"),
                    },
                )
                .await;
            return None;
        }
    };
    let Request::Hello(ref hello) = envelope.envelope.req else {
        log::warn!("protocol error: first request must be Hello");
        let _ = wire
            .send_reply(
                envelope.envelope.id,
                Reply::Error {
                    message: "first request must be Hello".to_string(),
                },
            )
            .await;
        return None;
    };
    // Local clients must match PROTOCOL_VERSION strictly so upgrade/rollback replacement works.
    // Remote clients (Web RC / Android RC on v39) remain compatible across additive v40 fields.
    let accepted_protocol = if hello.protocol == PROTOCOL_VERSION {
        PROTOCOL_VERSION
    } else if is_remote && hello.protocol == 39 {
        39
    } else {
        // Clients of other builds parse this text (`daemon requires N`).
        let message = pled_harness_types::protocol_mismatch_message(hello.protocol);
        log::warn!("{message}");
        let _ = wire
            .send_reply(envelope.envelope.id, Reply::Error { message })
            .await;
        return None;
    };
    if let Err(error) = envelope.validate() {
        log::warn!("protocol error: Hello failed validation: {error}");
        let _ = wire
            .send_reply(
                envelope.envelope.id,
                Reply::Error {
                    message: error.to_string(),
                },
            )
            .await;
        return None;
    }
    let env = envelope.envelope;
    let Request::Hello(hello) = env.req else {
        // Verified above before validating `envelope`.
        return None;
    };
    if !wire
        .send_reply(
            env.id,
            Reply::Hello {
                daemon_version: control.app_version.clone(),
                protocol: accepted_protocol,
                pid: control.pid,
                host_name: control.host_name.clone(),
            },
        )
        .await
    {
        return None;
    }

    Some(hello)
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod input_tests;
