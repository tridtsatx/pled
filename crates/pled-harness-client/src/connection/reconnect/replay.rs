//! Reconcile daemon versions and replay Hello, subscriptions and the desired attachment.

use std::sync::atomic::{AtomicU64, Ordering};

use pled_harness_types::ids::ClientId;
use pled_harness_types::{
    Attach, AttachEnvelope, Envelope, PROTOCOL_VERSION, Reply, Request, SessionSnapshot,
};
use tokio_util::sync::CancellationToken;

use super::handshake::{
    BufferedEvents, HandshakeError, HandshakeFailure, client_error, is_terminal_handshake_error,
    read_reply_handshake, write_attach_handshake, write_handshake,
};
use super::{SupervisorCtx, stop_transport};
use crate::connection::{
    hello,
    transport::{Reader, Writer},
};
use crate::daemon_version::{Reconciled, Seen, reconcile};
use crate::{
    AttachAttempt, ClientError, ClientEvent, ClientOptions, LifecycleState, SnapshotObservation,
};

/// [`reconcile`] for the supervisor; `None` when it ended the event stream (an
/// older daemon that cannot be used, or a failed respawn).
pub(super) async fn reconcile_or_end(ctx: &mut SupervisorCtx, seen: Seen) -> Option<Reconciled> {
    // Version checks are skipped for a remote transport (`VersionCheck::unmanaged`), so a
    // socket is always there when this runs.
    let Some(socket) = ctx.dial.socket() else {
        return Some(Reconciled::Keep(None));
    };
    match reconcile(&ctx.opts, socket, seen).await {
        Ok(reconciled) => Some(reconciled),
        Err(error) => {
            stop_transport(ctx).await;
            ctx.events_tx.terminate(ClientEvent::Disconnected {
                context: ctx.lifecycle.context(),
                reason: error.to_string(),
            });
            None
        }
    }
}

pub(super) async fn do_reconnect_hello(
    write_half: &mut Writer,
    reader: &mut Reader,
    client_id: &ClientId,
    opts: &ClientOptions,
    cancel_token: &CancellationToken,
) -> Result<(String, u32, Option<String>, BufferedEvents), HandshakeFailure> {
    let hello = hello::envelope(opts, client_id);
    let timeout = opts.request_timeout;
    write_handshake(write_half, &hello, timeout, cancel_token)
        .await
        .map_err(|kind| HandshakeFailure::new(kind, BufferedEvents::default()))?;
    let (reply, events) = read_reply_handshake(reader, 1, timeout, cancel_token).await?;
    match reply {
        Reply::Hello {
            daemon_version,
            protocol,
            pid,
            host_name,
        } if protocol == PROTOCOL_VERSION => Ok((daemon_version, pid, host_name, events)),
        Reply::Hello { protocol, .. } => Err(HandshakeFailure::new(
            HandshakeError::Protocol { daemon: protocol },
            events,
        )),
        Reply::Error { message } => {
            let kind = match pled_harness_types::parse_protocol_mismatch(&message) {
                Some(daemon) => HandshakeError::Protocol { daemon },
                None => HandshakeError::Daemon(message),
            };
            Err(HandshakeFailure::new(kind, events))
        }
        _ => Err(HandshakeFailure::new(HandshakeError::Unexpected, events)),
    }
}

enum ReconnectAttachOutcome {
    Attached {
        snapshot: Box<SessionSnapshot>,
        events: BufferedEvents,
    },
    Error {
        message: String,
        events: BufferedEvents,
    },
    Retry(BufferedEvents),
    Fatal(HandshakeFailure),
}

pub(super) enum ReconnectDetachOutcome {
    Detached(BufferedEvents),
    Retry(BufferedEvents),
    Fatal(HandshakeFailure),
}

pub(super) enum ReconnectAttachResult {
    Attached {
        attempt: AttachAttempt,
        snapshot: Box<SessionSnapshot>,
        observation: SnapshotObservation,
    },
    Detached,
    Retry,
    Fatal {
        reason: String,
    },
    Error {
        attempt: AttachAttempt,
        target: Attach,
        reason: String,
    },
}

pub(super) struct AttachRetryCtx<'a> {
    pub(super) write_half: &'a mut Writer,
    pub(super) reader: &'a mut Reader,
    pub(super) lifecycle: &'a LifecycleState,
    pub(super) pending_events: &'a mut BufferedEvents,
    pub(super) next_id: &'a AtomicU64,
    pub(super) timeout: std::time::Duration,
    pub(super) cancel_token: &'a CancellationToken,
}

pub(super) async fn reconnect_attach_until_desired(
    ctx: AttachRetryCtx<'_>,
    mut attempt: AttachAttempt,
    connection_epoch: u64,
) -> ReconnectAttachResult {
    loop {
        match do_reconnect_attach(
            ctx.write_half,
            ctx.reader,
            &attempt,
            ctx.timeout,
            ctx.cancel_token,
        )
        .await
        {
            ReconnectAttachOutcome::Attached { snapshot, events } => {
                ctx.pending_events.merge(events);
                if ctx.pending_events.overflowed() {
                    return ReconnectAttachResult::Fatal {
                        reason: "client handshake event buffer overflow".into(),
                    };
                }
                if let Some(observation) =
                    ctx.lifecycle
                        .remember_reconnect(&attempt, connection_epoch, &snapshot)
                {
                    attempt.connection_epoch = connection_epoch;
                    return ReconnectAttachResult::Attached {
                        attempt,
                        snapshot,
                        observation,
                    };
                }
                let next = match ctx.lifecycle.desired_attach() {
                    Some(next) => next,
                    None => {
                        let detach_id = ctx.next_id.fetch_add(1, Ordering::Relaxed);
                        match do_reconnect_detach(
                            ctx.write_half,
                            ctx.reader,
                            detach_id,
                            ctx.timeout,
                            ctx.cancel_token,
                        )
                        .await
                        {
                            ReconnectDetachOutcome::Detached(events) => {
                                ctx.pending_events.merge(events);
                                if ctx.pending_events.overflowed() {
                                    return ReconnectAttachResult::Fatal {
                                        reason: "client handshake event buffer overflow".into(),
                                    };
                                }
                                let Some(next) = ctx.lifecycle.desired_attach() else {
                                    return ReconnectAttachResult::Detached;
                                };
                                next
                            }
                            ReconnectDetachOutcome::Retry(events) => {
                                ctx.pending_events.merge(events);
                                if ctx.pending_events.overflowed() {
                                    return ReconnectAttachResult::Fatal {
                                        reason: "client handshake event buffer overflow".into(),
                                    };
                                }
                                return ReconnectAttachResult::Retry;
                            }
                            ReconnectDetachOutcome::Fatal(failure) => {
                                return ReconnectAttachResult::Fatal {
                                    reason: client_error(failure.kind).to_string(),
                                };
                            }
                        }
                    }
                };
                if next.request_id == attempt.request_id
                    && next.idempotency_key == attempt.idempotency_key
                    && next.session_epoch == attempt.session_epoch
                {
                    return ReconnectAttachResult::Retry;
                }
                attempt = next;
            }
            ReconnectAttachOutcome::Error { message, events } => {
                ctx.pending_events.merge(events);
                return ReconnectAttachResult::Error {
                    target: attempt.target.clone(),
                    attempt,
                    reason: message,
                };
            }
            ReconnectAttachOutcome::Retry(events) => {
                ctx.pending_events.merge(events);
                return ReconnectAttachResult::Retry;
            }
            ReconnectAttachOutcome::Fatal(failure) => {
                return ReconnectAttachResult::Fatal {
                    reason: client_error(failure.kind).to_string(),
                };
            }
        }
    }
}

async fn do_reconnect_attach(
    write_half: &mut Writer,
    reader: &mut Reader,
    attempt: &AttachAttempt,
    timeout: std::time::Duration,
    cancel_token: &CancellationToken,
) -> ReconnectAttachOutcome {
    let envelope = AttachEnvelope::new(
        attempt.request_id,
        attempt.target.clone(),
        attempt.idempotency_key.clone(),
    )
    .with_history_window(attempt.history_limit, None);
    if let Err(kind) = write_attach_handshake(write_half, &envelope, timeout, cancel_token).await {
        return if is_terminal_handshake_error(&kind) {
            ReconnectAttachOutcome::Fatal(HandshakeFailure::new(kind, BufferedEvents::default()))
        } else {
            ReconnectAttachOutcome::Retry(BufferedEvents::default())
        };
    }
    let (reply, events) =
        match read_reply_handshake(reader, attempt.request_id, timeout, cancel_token).await {
            Ok(result) => result,
            Err(failure) => {
                return if is_terminal_handshake_error(&failure.kind) {
                    ReconnectAttachOutcome::Fatal(failure)
                } else {
                    ReconnectAttachOutcome::Retry(failure.events)
                };
            }
        };
    match reply {
        Reply::Attached(snapshot) => ReconnectAttachOutcome::Attached {
            snapshot: Box::new(snapshot),
            events,
        },
        Reply::Error { message } => ReconnectAttachOutcome::Error { message, events },
        Reply::NoModel => ReconnectAttachOutcome::Error {
            message: ClientError::NoModel.to_string(),
            events,
        },
        _ => {
            ReconnectAttachOutcome::Fatal(HandshakeFailure::new(HandshakeError::Unexpected, events))
        }
    }
}

/// Replay the caller's `Subscribe` on a new connection. The daemon keeps interest per
/// connection, so without this a reconnected client would silently get every agent's
/// stream again. It goes out before the attach, so the new session forwarder filters
/// from its first event. A daemon that refuses it leaves the default (everything),
/// which costs volume, never correctness.
pub(super) async fn do_reconnect_subscribe(
    write_half: &mut Writer,
    reader: &mut Reader,
    request_id: u64,
    request: Request,
    timeout: std::time::Duration,
    cancel_token: &CancellationToken,
) -> Result<BufferedEvents, HandshakeFailure> {
    let envelope = Envelope {
        id: request_id,
        req: request,
    };
    write_handshake(write_half, &envelope, timeout, cancel_token)
        .await
        .map_err(|kind| HandshakeFailure::new(kind, BufferedEvents::default()))?;
    let (reply, events) = read_reply_handshake(reader, request_id, timeout, cancel_token).await?;
    if let Reply::Error { message } = reply {
        log::warn!("daemon refused the replayed subscription: {message}");
    }
    Ok(events)
}

pub(super) async fn do_reconnect_detach(
    write_half: &mut Writer,
    reader: &mut Reader,
    request_id: u64,
    timeout: std::time::Duration,
    cancel_token: &CancellationToken,
) -> ReconnectDetachOutcome {
    let envelope = Envelope {
        id: request_id,
        req: Request::Detach,
    };
    if let Err(kind) = write_handshake(write_half, &envelope, timeout, cancel_token).await {
        return if is_terminal_handshake_error(&kind) {
            ReconnectDetachOutcome::Fatal(HandshakeFailure::new(kind, BufferedEvents::default()))
        } else {
            ReconnectDetachOutcome::Retry(BufferedEvents::default())
        };
    }
    match read_reply_handshake(reader, request_id, timeout, cancel_token).await {
        Ok((Reply::Ok, events)) => ReconnectDetachOutcome::Detached(events),
        Ok((Reply::Error { .. }, events)) => ReconnectDetachOutcome::Retry(events),
        Ok((_, events)) => {
            ReconnectDetachOutcome::Fatal(HandshakeFailure::new(HandshakeError::Unexpected, events))
        }
        Err(failure) => {
            if is_terminal_handshake_error(&failure.kind) {
                ReconnectDetachOutcome::Fatal(failure)
            } else {
                ReconnectDetachOutcome::Retry(failure.events)
            }
        }
    }
}
