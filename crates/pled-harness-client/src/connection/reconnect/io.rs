//! Per-generation reader, writer and bounded NDJSON framing.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pled_harness_types::{Reply, ServerMessage};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

use crate::connection::transport::{Reader, Writer};
use crate::{
    AttachAttempt, ClientEvent, EventSink, LifecycleState,
    lifecycle::clear_unacknowledged_attach_state, lock,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WriterStatus {
    Running,
    Failed,
}

pub(in crate::connection) struct WriterGeneration {
    sender: mpsc::Sender<String>,
    status: watch::Receiver<WriterStatus>,
    cancel: CancellationToken,
    handle: tokio::task::JoinHandle<()>,
}

impl WriterGeneration {
    pub(in crate::connection) fn sender(&self) -> mpsc::Sender<String> {
        self.sender.clone()
    }

    pub(super) fn status(&mut self) -> &mut watch::Receiver<WriterStatus> {
        &mut self.status
    }

    async fn shutdown(self) {
        self.cancel.cancel();
        if let Err(error) = self.handle.await {
            log::warn!("writer task failed during shutdown: {error}");
        }
    }
}

pub(in crate::connection) fn spawn_writer(
    write_half: Writer,
    cancel_token: CancellationToken,
    write_timeout: std::time::Duration,
) -> WriterGeneration {
    let (sender, receiver) = mpsc::channel(128);
    let writer_cancel = cancel_token.child_token();
    let (failed, status) = watch::channel(WriterStatus::Running);
    let handle = tokio::spawn(run_writer(
        write_half,
        receiver,
        writer_cancel.clone(),
        failed,
        write_timeout,
    ));
    WriterGeneration {
        sender,
        status,
        cancel: writer_cancel,
        handle,
    }
}

async fn run_writer<W>(
    mut write_half: W,
    mut receiver: mpsc::Receiver<String>,
    cancel_token: CancellationToken,
    failed: watch::Sender<WriterStatus>,
    write_timeout: std::time::Duration,
) where
    W: AsyncWrite + Unpin,
{
    loop {
        let line = tokio::select! {
            biased;
            _ = cancel_token.cancelled() => return,
            message = receiver.recv() => {
                let Some(message) = message else { return; };
                message
            }
        };
        let deadline = tokio::time::Instant::now() + write_timeout;
        let result = tokio::select! {
            biased;
            _ = cancel_token.cancelled() => return,
            result = tokio::time::timeout_at(deadline, async {
                write_half.write_all(line.as_bytes()).await?;
                write_half.flush().await
            }) => result,
        };
        let Ok(Ok(())) = result else {
            let _ = failed.send(WriterStatus::Failed);
            return;
        };
    }
}

pub(in crate::connection) async fn emit_event(
    events_tx: &EventSink,
    _dropped_events: &AtomicUsize,
    event: ClientEvent,
) {
    events_tx.emit(event);
}

pub(in crate::connection) fn fail_pending(
    pending: &Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>,
    pending_attaches: &Arc<Mutex<HashMap<u64, AttachAttempt>>>,
) {
    lock(pending).clear();
    lock(pending_attaches).clear();
}

pub(super) async fn stop_transport(ctx: &mut super::SupervisorCtx) {
    ctx.connected.store(false, Ordering::Relaxed);
    *lock(&ctx.writer_tx_holder) = None;
    fail_pending(&ctx.pending, &ctx.pending_attaches);
    if let Some(writer) = ctx.writer.take() {
        writer.shutdown().await;
    }
}

pub(in crate::connection) const MAX_NDJSON_LINE: usize = 8 * 1024 * 1024;
const SHRINK_LINE_CAPACITY: usize = 64 * 1024;

pub(super) enum NdjsonLineError {
    Io(std::io::Error),
    Overflow,
}

pub(super) async fn read_ndjson_line<R>(
    reader: &mut R,
    line: &mut Vec<u8>,
) -> Result<usize, NdjsonLineError>
where
    R: AsyncBufRead + Unpin,
{
    line.clear();
    loop {
        let (consumed, done, overflow) = {
            let available = reader.fill_buf().await.map_err(NdjsonLineError::Io)?;
            if available.is_empty() {
                return Ok(line.len());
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
            return Err(NdjsonLineError::Overflow);
        }
        if done {
            return Ok(line.len());
        }
    }
}

pub(super) fn line_overflow_message() -> String {
    format!("NDJSON line too long: exceeds {MAX_NDJSON_LINE} bytes")
}

pub(super) enum ReaderExit {
    Cancelled,
    Retryable(String),
    Terminal(String),
}

pub(super) async fn run_reader(
    reader: &mut Reader,
    pending: &Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>,
    pending_attaches: &Arc<Mutex<HashMap<u64, AttachAttempt>>>,
    events_tx: &EventSink,
    lifecycle: &LifecycleState,
    writer_status: &mut watch::Receiver<WriterStatus>,
    cancel_token: &CancellationToken,
) -> ReaderExit {
    let mut line = Vec::new();
    loop {
        tokio::select! {
            _ = cancel_token.cancelled() => return ReaderExit::Cancelled,
            _ = writer_status.changed() => {
                let reason = match &*writer_status.borrow() {
                    WriterStatus::Running => "writer exited",
                    WriterStatus::Failed => "writer failed",
                };
                return ReaderExit::Retryable(reason.into());
            }
            result = read_ndjson_line(reader, &mut line) => {
                match result {
                    Ok(0) => return ReaderExit::Retryable("server closed connection".into()),
                    Ok(_) => {
                        let parsed = if line.iter().all(|byte| byte.is_ascii_whitespace()) {
                            None
                        } else {
                            Some(serde_json::from_slice::<ServerMessage>(&line))
                        };
                        if line.capacity() > SHRINK_LINE_CAPACITY {
                            line = Vec::new();
                        }
                        let Some(parsed) = parsed else {
                            continue;
                        };
                        match parsed {
                            Ok(ServerMessage::Reply { id, reply }) => {
                                let attempt = lock(pending_attaches).remove(&id);
                                let tx = lock(pending).remove(&id);
                                if let Reply::Attached(snapshot) = &reply {
                                    let observation = attempt
                                        .as_ref()
                                        .zip(tx.as_ref())
                                        .and_then(|(attempt, tx)| {
                                            if tx.is_closed() {
                                                None
                                            } else {
                                                lifecycle.remember_if_current(attempt, snapshot)
                                            }
                                        });
                                    if let Some(observation) = observation {
                                        if tx
                                            .as_ref()
                                            .is_some_and(|tx| tx.is_closed())
                                            && let Some(attempt) = attempt.as_ref()
                                        {
                                            clear_unacknowledged_attach_state(
                                                lifecycle,
                                                attempt,
                                            );
                                        }
                                        if observation.monotonic
                                            && lifecycle.session().as_ref()
                                                == Some(&snapshot.meta.id)
                                        {
                                            events_tx.snapshot_applied(
                                                &snapshot.meta.id,
                                                snapshot.seq,
                                            );
                                        }
                                    }
                                }
                                if let Reply::Snapshot(snapshot) = &reply
                                    && let Some(observation) =
                                        lifecycle.observe_snapshot(snapshot)
                                    && observation.monotonic
                                    && lifecycle.session().as_ref() == Some(&snapshot.meta.id)
                                {
                                    events_tx
                                        .snapshot_applied(&snapshot.meta.id, snapshot.seq);
                                }
                                if let Some(tx) = tx {
                                    let _ = tx.send(reply);
                                }
                            }
                            Ok(ServerMessage::Event { seq, event }) => {
                                if let Some(context) = lifecycle.accepted_event_context(seq, &event)
                                    && !events_tx.emit(ClientEvent::Event { context, seq, event })
                                {
                                    return ReaderExit::Retryable("client event queue closed".into());
                                }
                            }
                            Ok(ServerMessage::Resync { current_seq }) => {
                                if let Some(context) = lifecycle.accepted_resync_context(current_seq)
                                    && !events_tx.emit_resync(context, current_seq)
                                {
                                    return ReaderExit::Retryable("client event queue closed".into());
                                }
                            }
                            Err(error) => {
                                log::error!(
                                    "protocol error: failed to deserialize ServerMessage: {error}"
                                );
                            }
                        }
                    }
                    Err(NdjsonLineError::Io(error)) => {
                        return ReaderExit::Retryable(format!("read error: {error}"));
                    }
                    Err(NdjsonLineError::Overflow) => {
                        return ReaderExit::Terminal(line_overflow_message());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "io_tests.rs"]
mod io_tests;
