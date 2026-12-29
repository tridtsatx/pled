//! Supervise live transports and commit reconnected sessions.

mod handshake;
mod io;
mod replay;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pled_harness_types::ids::ClientId;
use pled_harness_types::{Reply, Request};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::transport::{Dial, Reader};
use crate::daemon_version::{Reconciled, Seen, VersionCheck};
use crate::{AttachAttempt, ClientEvent, ClientOptions, EventSink, LifecycleState, lock};
pub(super) use handshake::{
    BufferedEvents, BufferedServerEvent, client_error, read_reply_handshake, write_handshake,
};
use handshake::{HandshakeError, is_terminal_handshake_error};
pub(super) use io::{MAX_NDJSON_LINE, emit_event, fail_pending, spawn_writer};
use io::{ReaderExit, WriterGeneration, run_reader, stop_transport};
use replay::{
    AttachRetryCtx, ReconnectAttachResult, ReconnectDetachOutcome, do_reconnect_detach,
    do_reconnect_hello, do_reconnect_subscribe, reconcile_or_end, reconnect_attach_until_desired,
};

fn next_backoff(cur: std::time::Duration) -> std::time::Duration {
    match cur.as_millis() {
        500 => std::time::Duration::from_secs(1),
        1000 => std::time::Duration::from_secs(2),
        2000 => std::time::Duration::from_secs(4),
        _ => std::time::Duration::from_secs(8),
    }
}

pub(super) struct SupervisorCtx {
    pub reader: Reader,
    pub dial: Dial,
    pub client_id: ClientId,
    pub opts: ClientOptions,
    pub next_id: Arc<AtomicU64>,
    pub pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>,
    pub pending_attaches: Arc<Mutex<HashMap<u64, AttachAttempt>>>,
    pub events_tx: EventSink,
    pub dropped_events: Arc<AtomicUsize>,
    pub writer_tx_holder: Arc<Mutex<Option<mpsc::Sender<String>>>>,
    pub connected: Arc<AtomicBool>,
    pub host_name: Arc<std::sync::RwLock<Option<String>>>,
    pub writer: Option<WriterGeneration>,
    pub lifecycle: Arc<LifecycleState>,
    pub cancel_token: CancellationToken,
    /// The last `Subscribe` the caller sent; replayed on every new connection.
    pub interest: super::DesiredInterest,
}

pub(super) async fn run_supervisor(mut ctx: SupervisorCtx) {
    run_supervisor_loop(&mut ctx).await;
    stop_transport(&mut ctx).await;
}

async fn run_supervisor_loop(ctx: &mut SupervisorCtx) {
    loop {
        if ctx.cancel_token.is_cancelled() {
            break;
        }
        if ctx.events_tx.is_closed() {
            stop_transport(ctx).await;
            break;
        }
        let Some(writer) = ctx.writer.as_mut() else {
            let context = ctx.lifecycle.context();
            stop_transport(ctx).await;
            ctx.events_tx.terminate(ClientEvent::Disconnected {
                context,
                reason: "writer unavailable".into(),
            });
            return;
        };
        let reason = run_reader(
            &mut ctx.reader,
            &ctx.pending,
            &ctx.pending_attaches,
            &ctx.events_tx,
            &ctx.lifecycle,
            writer.status(),
            &ctx.cancel_token,
        )
        .await;
        let reason = match reason {
            ReaderExit::Cancelled => break,
            ReaderExit::Terminal(reason) => {
                let context = ctx.lifecycle.context();
                stop_transport(ctx).await;
                ctx.events_tx
                    .terminate(ClientEvent::Disconnected { context, reason });
                return;
            }
            ReaderExit::Retryable(reason) => reason,
        };
        if ctx.cancel_token.is_cancelled() {
            break;
        }
        if ctx.events_tx.is_closed() {
            stop_transport(ctx).await;
            break;
        }

        log::warn!("daemon connection lost: {reason}");
        stop_transport(ctx).await;
        emit_event(
            &ctx.events_tx,
            &ctx.dropped_events,
            ClientEvent::Disconnected {
                context: ctx.lifecycle.context(),
                reason,
            },
        )
        .await;
        if ctx.events_tx.is_closed() {
            stop_transport(ctx).await;
            return;
        }

        let mut reconnect_attempt = 1u32;
        let mut backoff = std::time::Duration::from_millis(500);
        let mut pending_events = BufferedEvents::default();
        // What this reconnect cycle did about a daemon of an older build (one
        // verdict per cycle, so a respawn that comes back old ends here).
        let mut version = match ctx.dial {
            Dial::Socket(_) => VersionCheck::default(),
            Dial::Remote(_) => VersionCheck::unmanaged(),
        };

        let next_reader = loop {
            if ctx.cancel_token.is_cancelled() {
                return;
            }
            if ctx.events_tx.is_closed() {
                stop_transport(ctx).await;
                return;
            }
            emit_event(
                &ctx.events_tx,
                &ctx.dropped_events,
                ClientEvent::Reconnecting {
                    context: ctx.lifecycle.context(),
                    attempt: reconnect_attempt,
                },
            )
            .await;
            if ctx.events_tx.is_closed() {
                stop_transport(ctx).await;
                return;
            }
            reconnect_attempt = reconnect_attempt.saturating_add(1);
            let delay = backoff;
            backoff = next_backoff(backoff);
            tokio::select! {
                _ = ctx.cancel_token.cancelled() => return,
                _ = tokio::time::sleep(delay) => {}
            }
            if ctx.cancel_token.is_cancelled() {
                return;
            }
            let stream = tokio::select! {
                biased;
                _ = ctx.cancel_token.cancelled() => return,
                result = ctx.dial.open() => result,
            };
            let (mut current_reader, mut write_half) = match stream {
                Ok(halves) => halves,
                Err(error) if ctx.dial.refused(&error) => {
                    log::info!("reconnect refused for good: {error}");
                    stop_transport(ctx).await;
                    ctx.events_tx.terminate(ClientEvent::Disconnected {
                        context: ctx.lifecycle.context(),
                        reason: error.to_string(),
                    });
                    return;
                }
                Err(error) => {
                    log::debug!("reconnect attempt failed: {error}");
                    continue;
                }
            };
            let hello = match do_reconnect_hello(
                &mut write_half,
                &mut current_reader,
                &ctx.client_id,
                &ctx.opts,
                &ctx.cancel_token,
            )
            .await
            {
                Ok(hello) => hello,
                Err(failure) => {
                    if let HandshakeError::Protocol { daemon } = failure.kind
                        && !version.settled()
                    {
                        let Some(reconciled) =
                            reconcile_or_end(ctx, Seen::OtherProtocol(daemon)).await
                        else {
                            return;
                        };
                        if let Reconciled::Reconnect(change) = reconciled {
                            // Whatever the old daemon sent is stale now.
                            pending_events = BufferedEvents::default();
                            version.reconnect(change);
                            continue;
                        }
                    }
                    if is_terminal_handshake_error(&failure.kind) {
                        let reason = client_error(failure.kind).to_string();
                        stop_transport(ctx).await;
                        ctx.events_tx.terminate(ClientEvent::Disconnected {
                            context: ctx.lifecycle.context(),
                            reason,
                        });
                        return;
                    }
                    pending_events.merge(failure.events);
                    continue;
                }
            };
            let (daemon_version, pid, host_name, events) = hello;
            if let Some(name) = host_name {
                *ctx.host_name.write().unwrap_or_else(|e| e.into_inner()) = Some(name);
            }
            if daemon_version != ctx.opts.app_version && !version.settled() {
                let seen = Seen::SameProtocol(daemon_version.clone());
                let Some(reconciled) = reconcile_or_end(ctx, seen).await else {
                    return;
                };
                match reconciled {
                    Reconciled::Keep(change) => version.keep(change),
                    Reconciled::Reconnect(change) => {
                        // Whatever the old daemon sent is stale now.
                        pending_events = BufferedEvents::default();
                        version.reconnect(change);
                        continue;
                    }
                }
            }
            pending_events.merge(events);
            let subscribe = lock(&ctx.interest)
                .clone()
                .map(|(agents, all)| Request::Subscribe { agents, all });
            if let Some(subscribe) = subscribe {
                match do_reconnect_subscribe(
                    &mut write_half,
                    &mut current_reader,
                    ctx.next_id.fetch_add(1, Ordering::Relaxed),
                    subscribe,
                    ctx.opts.request_timeout,
                    &ctx.cancel_token,
                )
                .await
                {
                    Ok(events) => pending_events.merge(events),
                    Err(failure) => {
                        if is_terminal_handshake_error(&failure.kind) {
                            let reason = client_error(failure.kind).to_string();
                            stop_transport(ctx).await;
                            ctx.events_tx.terminate(ClientEvent::Disconnected {
                                context: ctx.lifecycle.context(),
                                reason,
                            });
                            return;
                        }
                        pending_events.merge(failure.events);
                        continue;
                    }
                }
            }
            if pending_events.overflowed() {
                ctx.events_tx.terminate(ClientEvent::Disconnected {
                    context: ctx.lifecycle.context(),
                    reason: "client handshake event buffer overflow".into(),
                });
                return;
            }
            let connection_epoch = ctx.lifecycle.advance_connection();
            let desired = ctx
                .lifecycle
                .renew_attach_request_id(ctx.next_id.fetch_add(1, Ordering::Relaxed));
            let attach_result = if let Some(attempt) = desired {
                reconnect_attach_until_desired(
                    AttachRetryCtx {
                        write_half: &mut write_half,
                        reader: &mut current_reader,
                        lifecycle: &ctx.lifecycle,
                        pending_events: &mut pending_events,
                        next_id: ctx.next_id.as_ref(),
                        timeout: ctx.opts.request_timeout,
                        cancel_token: &ctx.cancel_token,
                    },
                    attempt,
                    connection_epoch,
                )
                .await
            } else {
                ReconnectAttachResult::Detached
            };
            let (accepted_attempt, snapshot, snapshot_observation) = match attach_result {
                ReconnectAttachResult::Attached {
                    attempt,
                    snapshot,
                    observation,
                } => (Some(attempt), Some(snapshot), Some(observation)),
                ReconnectAttachResult::Detached => (None, None, None),
                ReconnectAttachResult::Retry => {
                    if pending_events.overflowed() {
                        ctx.events_tx.terminate(ClientEvent::Disconnected {
                            context: ctx.lifecycle.context(),
                            reason: "client handshake event buffer overflow".into(),
                        });
                        return;
                    }
                    continue;
                }
                ReconnectAttachResult::Fatal { reason } => {
                    ctx.events_tx.terminate(ClientEvent::Disconnected {
                        context: ctx.lifecycle.context(),
                        reason,
                    });
                    return;
                }
                ReconnectAttachResult::Error {
                    attempt,
                    target,
                    reason,
                } => {
                    if pending_events.overflowed() {
                        ctx.events_tx.terminate(ClientEvent::Disconnected {
                            context: ctx.lifecycle.context(),
                            reason: "client handshake event buffer overflow".into(),
                        });
                        return;
                    }
                    let Some(context) = ctx.lifecycle.clear_failed_attach(&attempt) else {
                        continue;
                    };
                    log::error!("reconnect attach failed: {reason}");
                    emit_event(
                        &ctx.events_tx,
                        &ctx.dropped_events,
                        ClientEvent::AttachFailed {
                            context,
                            attach: target,
                            reason,
                        },
                    )
                    .await;
                    continue;
                }
            };
            if pending_events.overflowed() {
                ctx.events_tx.terminate(ClientEvent::Disconnected {
                    context: ctx.lifecycle.context(),
                    reason: "client handshake event buffer overflow".into(),
                });
                return;
            }
            let snapshot_id = snapshot.as_ref().map(|snapshot| snapshot.meta.id.clone());
            let writer_tx_holder = ctx.writer_tx_holder.clone();
            let connected = ctx.connected.clone();
            let writer_cancel = ctx.cancel_token.clone();
            let write_timeout = ctx.opts.request_timeout;
            let mut write_half = Some(write_half);
            let mut prepared_writer = None;
            let reconnect_context = ctx.lifecycle.commit_connection(
                accepted_attempt.as_ref(),
                snapshot_id.as_ref(),
                || {
                    if let Some(half) = write_half.take() {
                        let writer = spawn_writer(half, writer_cancel, write_timeout);
                        *lock(&writer_tx_holder) = Some(writer.sender());
                        connected.store(true, Ordering::Relaxed);
                        prepared_writer = Some(writer);
                    }
                },
            );
            let Some(reconnect_context) = reconnect_context else {
                let Some(mut write_half) = write_half else {
                    stop_transport(ctx).await;
                    ctx.events_tx.terminate(ClientEvent::Disconnected {
                        context: ctx.lifecycle.context(),
                        reason: "connection commit failed".into(),
                    });
                    return;
                };
                let detach_id = ctx.next_id.fetch_add(1, Ordering::Relaxed);
                match do_reconnect_detach(
                    &mut write_half,
                    &mut current_reader,
                    detach_id,
                    ctx.opts.request_timeout,
                    &ctx.cancel_token,
                )
                .await
                {
                    ReconnectDetachOutcome::Detached(events)
                    | ReconnectDetachOutcome::Retry(events) => {
                        pending_events.merge(events);
                        if pending_events.overflowed() {
                            ctx.events_tx.terminate(ClientEvent::Disconnected {
                                context: ctx.lifecycle.context(),
                                reason: "client handshake event buffer overflow".into(),
                            });
                            return;
                        }
                    }
                    ReconnectDetachOutcome::Fatal(failure) => {
                        let reason = client_error(failure.kind).to_string();
                        stop_transport(ctx).await;
                        ctx.events_tx.terminate(ClientEvent::Disconnected {
                            context: ctx.lifecycle.context(),
                            reason,
                        });
                        return;
                    }
                }
                continue;
            };
            let Some(writer) = prepared_writer else {
                stop_transport(ctx).await;
                ctx.events_tx.terminate(ClientEvent::Disconnected {
                    context: ctx.lifecycle.context(),
                    reason: "connection commit failed".into(),
                });
                return;
            };
            ctx.writer = Some(writer);
            let (buffered_events, resync_needed, resync_seq, _) =
                std::mem::take(&mut pending_events).into_parts();
            log::info!("reconnected to daemon: pid={pid}, daemon_version={daemon_version}");
            emit_event(
                &ctx.events_tx,
                &ctx.dropped_events,
                ClientEvent::Connected {
                    context: reconnect_context.clone(),
                    daemon_version,
                    pid,
                    version_change: version.change.take(),
                },
            )
            .await;
            if ctx.events_tx.is_closed() {
                stop_transport(ctx).await;
                return;
            }
            for event in buffered_events {
                let BufferedServerEvent::Event { seq, event } = event else {
                    continue;
                };
                if let Some(context) = ctx.lifecycle.accepted_event_context(seq, event.as_ref()) {
                    emit_event(
                        &ctx.events_tx,
                        &ctx.dropped_events,
                        ClientEvent::Event {
                            context,
                            seq,
                            event: *event,
                        },
                    )
                    .await;
                }
            }
            if let Some(snapshot) = snapshot {
                if snapshot_observation.is_some_and(|observation| observation.monotonic) {
                    ctx.events_tx
                        .snapshot_applied(&snapshot.meta.id, snapshot.seq);
                }
                emit_event(
                    &ctx.events_tx,
                    &ctx.dropped_events,
                    ClientEvent::Snapshot {
                        context: reconnect_context.clone(),
                        snapshot,
                    },
                )
                .await;
            }
            if resync_needed
                && let Some(context) = ctx.lifecycle.accepted_resync_context(resync_seq)
            {
                ctx.events_tx.emit_resync(context, resync_seq);
            }
            break current_reader;
        };
        ctx.reader = next_reader;
    }
}
