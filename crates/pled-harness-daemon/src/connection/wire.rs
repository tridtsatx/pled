//! Ordered outbound NDJSON, byte budget, resync signals and writer lifecycle.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pled_harness_types::{Event, Reply, ServerMessage};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::{MAX_CONTROL_BURST, MAX_NDJSON_LINE};

const MAX_OUTBOUND_LINE: usize = MAX_NDJSON_LINE;
const WIRE_BYTE_BUDGET: usize = 8 * 1024 * 1024;
const WIRE_PERMIT_GRANULARITY: usize = 512;
const WIRE_PERMIT_BUDGET: usize = WIRE_BYTE_BUDGET / WIRE_PERMIT_GRANULARITY;
const WIRE_QUEUE_CAP: usize = 1024;
/// Soft cap on the data lines the writer joins into one write; one longer line is
/// still written whole. Nothing waits for a batch to fill.
const WIRE_WRITE_BATCH: usize = 64 * 1024;

fn ndjson(line: String) -> String {
    let mut line = line;
    line.push('\n');
    line
}

fn wire_permits(bytes: usize) -> u32 {
    // The limit is on JSON, not its LF. A maximum record plus LF travels alone.
    bytes
        .div_ceil(WIRE_PERMIT_GRANULARITY)
        .clamp(1, WIRE_PERMIT_BUDGET) as u32
}

type ResyncState = Arc<Mutex<Option<Option<u64>>>>;

#[derive(Clone)]
pub(super) struct ResyncControl {
    tx: mpsc::Sender<()>,
    state: ResyncState,
}

impl ResyncControl {
    pub(super) fn new() -> (Self, mpsc::Receiver<()>) {
        let (tx, rx) = mpsc::channel(1);
        (
            Self {
                tx,
                state: Arc::new(Mutex::new(None)),
            },
            rx,
        )
    }

    pub(super) fn signal(&self, current_seq: Option<u64>) {
        let mut pending = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *pending = Some(match (*pending, current_seq) {
            (None, next) => next,
            (Some(None), _) => None,
            (Some(Some(previous)), Some(next)) => Some(previous.max(next)),
            (Some(Some(_)), None) => None,
        });
        drop(pending);
        let _ = self.tx.try_send(());
    }

    pub(super) fn take(&self) -> Option<Option<u64>> {
        let mut pending = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        pending.take()
    }
}

struct OutboundLine {
    text: String,
    written: Option<oneshot::Sender<bool>>,
    permit: OwnedSemaphorePermit,
}

#[derive(Clone)]
pub(super) struct WireSender {
    remote: bool,
    tx: mpsc::Sender<OutboundLine>,
    resync: ResyncControl,
    budget: Arc<Semaphore>,
    shutdown: CancellationToken,
    lifecycle: CancellationToken,
}

impl WireSender {
    fn reply_line(&self, id: u64, mut reply: Reply) -> Result<String, serde_json::Error> {
        // The id (also in the URL) authorizes both reads and deletes. Status is reply-only:
        // neither session snapshots nor events carry it.
        if self.remote
            && let Reply::TelemetryStatus(status) = &mut reply
        {
            status.id = None;
            status.page_url = None;
        }
        serde_json::to_string(&ServerMessage::Reply { id, reply })
    }

    async fn reserve_outbound(&self, bytes: usize) -> Option<OwnedSemaphorePermit> {
        if self.shutdown.is_cancelled() || self.lifecycle.is_cancelled() {
            return None;
        }
        let budget = Arc::clone(&self.budget);
        tokio::select! {
            biased;
            _ = self.shutdown.cancelled() => None,
            _ = self.lifecycle.cancelled() => None,
            permit = budget.acquire_many_owned(wire_permits(bytes)) => permit.ok(),
        }
    }

    /// Outbound budget for the last line of a connection. Only `lifecycle` may
    /// refuse it: a shutdown reply is enqueued *after* the shutdown was
    /// requested, so gating it on `shutdown` would drop exactly the line the
    /// client is waiting for.
    async fn reserve_outbound_final(&self, bytes: usize) -> Option<OwnedSemaphorePermit> {
        if self.lifecycle.is_cancelled() {
            return None;
        }
        let budget = Arc::clone(&self.budget);
        tokio::select! {
            biased;
            _ = self.lifecycle.cancelled() => None,
            permit = budget.acquire_many_owned(wire_permits(bytes)) => permit.ok(),
        }
    }

    fn try_reserve_outbound(&self, bytes: usize) -> Option<OwnedSemaphorePermit> {
        self.budget
            .clone()
            .try_acquire_many_owned(wire_permits(bytes))
            .ok()
    }

    fn drop_event(
        &self,
        seq: u64,
        bytes: usize,
        dropped_events: &AtomicUsize,
        reason: &str,
    ) -> bool {
        let count = dropped_events.fetch_add(1, Ordering::Relaxed) + 1;
        log::warn!("{reason}, dropped seq={seq} bytes={bytes} dropped_events={count}");
        self.request_resync(Some(seq));
        true
    }

    async fn send_line(&self, text: String) -> bool {
        let Some(permit) = self.reserve_outbound(text.len()).await else {
            return false;
        };
        let (written_tx, written_rx) = oneshot::channel();
        let outbound = OutboundLine {
            text,
            written: Some(written_tx),
            permit,
        };
        let sent = tokio::select! {
            biased;
            _ = self.shutdown.cancelled() => return false,
            _ = self.lifecycle.cancelled() => return false,
            result = self.tx.send(outbound) => result.is_ok(),
        };
        if !sent {
            return false;
        }
        tokio::select! {
            biased;
            _ = self.shutdown.cancelled() => false,
            _ = self.lifecycle.cancelled() => false,
            written = written_rx => written.unwrap_or(false),
        }
    }

    /// Enqueue a line that must reach the client even when a shutdown is already
    /// in flight, and wait for it to be flushed. `lifecycle` is the only abort
    /// left: it is cancelled by `stop_wire_writer`, which only runs after this
    /// call returned. The writer task completes an in-progress write regardless
    /// of `shutdown` and drains what is already queued, so "reply then close"
    /// holds even when the server's shutdown token fires mid-flush.
    async fn send_line_final(&self, text: String) -> bool {
        let Some(permit) = self.reserve_outbound_final(text.len()).await else {
            return false;
        };
        let (written_tx, written_rx) = oneshot::channel();
        let outbound = OutboundLine {
            text,
            written: Some(written_tx),
            permit,
        };
        if self.tx.send(outbound).await.is_err() {
            return false;
        }
        tokio::select! {
            biased;
            _ = self.lifecycle.cancelled() => false,
            written = written_rx => written.unwrap_or(false),
        }
    }

    pub(super) async fn send_reply(&self, id: u64, reply: Reply) -> bool {
        let line = match self.reply_line(id, reply) {
            Ok(line) => line,
            Err(error) => {
                log::error!("failed to serialize ServerMessage: {error}");
                return false;
            }
        };
        if line.len() > MAX_OUTBOUND_LINE {
            log::warn!(
                "outbound reply {id} of {} bytes exceeds {MAX_OUTBOUND_LINE} bytes",
                line.len()
            );
            let message = format!(
                "reply of {} bytes exceeds the {MAX_OUTBOUND_LINE} byte wire limit",
                line.len()
            );
            return match self.reply_line(id, Reply::Error { message }) {
                Ok(line) => self.send_line(ndjson(line)).await,
                Err(error) => {
                    log::error!("failed to serialize ServerMessage: {error}");
                    false
                }
            };
        }
        self.send_line(ndjson(line)).await
    }

    /// `send_reply` for the last line of a connection: survives a shutdown token
    /// that is already cancelled.
    pub(super) async fn send_reply_final(&self, id: u64, reply: Reply) -> bool {
        let line = match self.reply_line(id, reply) {
            Ok(line) => line,
            Err(error) => {
                log::error!("failed to serialize ServerMessage: {error}");
                return false;
            }
        };
        if line.len() > MAX_OUTBOUND_LINE {
            log::warn!(
                "outbound reply {id} of {} bytes exceeds {MAX_OUTBOUND_LINE} bytes",
                line.len()
            );
            let message = format!(
                "reply of {} bytes exceeds the {MAX_OUTBOUND_LINE} byte wire limit",
                line.len()
            );
            return match self.reply_line(id, Reply::Error { message }) {
                Ok(line) => self.send_line_final(ndjson(line)).await,
                Err(error) => {
                    log::error!("failed to serialize ServerMessage: {error}");
                    false
                }
            };
        }
        self.send_line_final(ndjson(line)).await
    }

    pub(super) fn request_resync(&self, current_seq: Option<u64>) {
        self.resync.signal(current_seq);
    }

    pub(super) async fn send_event(
        &self,
        seq: u64,
        event: Event,
        dropped_events: &AtomicUsize,
    ) -> bool {
        let lossy = event.is_lossy_delta();
        let line = match serde_json::to_string(&ServerMessage::Event { seq, event }) {
            Ok(line) => line,
            Err(error) => {
                log::error!("failed to serialize ServerMessage: {error}");
                return false;
            }
        };
        if line.len() > MAX_OUTBOUND_LINE {
            return self.drop_event(
                seq,
                line.len(),
                dropped_events,
                "outbound event exceeds the wire line limit",
            );
        }
        if lossy {
            let bytes = line.len() + 1;
            let Some(permit) = self.try_reserve_outbound(bytes) else {
                return self.drop_event(
                    seq,
                    bytes,
                    dropped_events,
                    "outbound wire budget exhausted",
                );
            };
            return match self.tx.try_send(OutboundLine {
                text: ndjson(line),
                written: None,
                permit,
            }) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    self.drop_event(seq, bytes, dropped_events, "connection event queue full")
                }
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            };
        }
        self.send_line(ndjson(line)).await
    }
}

enum WriterWake {
    Cancelled,
    Control(Option<()>),
    Data(Option<OutboundLine>),
}

async fn write_wire_line<W>(writer: &mut W, line: &str, lifecycle: &CancellationToken) -> bool
where
    W: AsyncWrite + Unpin,
{
    let write = async {
        writer.write_all(line.as_bytes()).await?;
        writer.flush().await
    };
    tokio::pin!(write);
    tokio::select! {
        biased;
        _ = lifecycle.cancelled() => false,
        result = &mut write => result.is_ok(),
    }
}

struct WriterFinished(CancellationToken);

impl Drop for WriterFinished {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

fn spawn_wire_writer<W>(
    mut writer: W,
    mut data_rx: mpsc::Receiver<OutboundLine>,
    resync: ResyncControl,
    mut control_rx: mpsc::Receiver<()>,
    lifecycle: CancellationToken,
    finished: CancellationToken,
) -> JoinHandle<()>
where
    W: AsyncWrite + Unpin + Send + 'static,
{
    // The writer deliberately takes no server-wide shutdown token. The final
    // line of a connection is enqueued *after* that shutdown was requested, so
    // exiting on it would drop the very reply the client is blocked on.
    // Teardown is owned by the connection through `lifecycle`, which
    // `stop_wire_writer` cancels on every exit path.
    tokio::spawn(async move {
        let _finished = WriterFinished(finished);
        let mut batch: Vec<OutboundLine> = Vec::new();
        let mut joined = String::new();
        let mut data_open = true;
        let mut control_open = true;
        let mut control_streak = 0;
        while data_open || control_open {
            let prefer_control = control_streak < MAX_CONTROL_BURST;
            let wake = if prefer_control {
                tokio::select! {
                    biased;
                    _ = lifecycle.cancelled() => WriterWake::Cancelled,
                    control = control_rx.recv(), if control_open => WriterWake::Control(control),
                    data = data_rx.recv(), if data_open => WriterWake::Data(data),
                }
            } else {
                tokio::select! {
                    biased;
                    _ = lifecycle.cancelled() => WriterWake::Cancelled,
                    data = data_rx.recv(), if data_open => WriterWake::Data(data),
                    control = control_rx.recv(), if control_open => WriterWake::Control(control),
                }
            };
            match wake {
                WriterWake::Cancelled => break,
                WriterWake::Control(Some(())) => {
                    let Some(current_seq) = resync.take() else {
                        continue;
                    };
                    let mut line =
                        match serde_json::to_string(&ServerMessage::Resync { current_seq }) {
                            Ok(line) => line,
                            Err(error) => {
                                log::error!("failed to serialize ServerMessage: {error}");
                                break;
                            }
                        };
                    line.push('\n');
                    if !write_wire_line(&mut writer, &line, &lifecycle).await {
                        break;
                    }
                    control_streak += 1;
                }
                WriterWake::Control(None) => control_open = false,
                WriterWake::Data(Some(outbound)) => {
                    // Everything already queued goes out in one write and one flush;
                    // each line's `written` ack fires only after that flush, and its
                    // budget permit is released only then.
                    batch.push(outbound);
                    let mut bytes = batch[0].text.len();
                    while bytes < WIRE_WRITE_BATCH {
                        let Ok(next) = data_rx.try_recv() else {
                            break;
                        };
                        bytes += next.text.len();
                        batch.push(next);
                    }
                    let delivered = if batch.len() == 1 {
                        write_wire_line(&mut writer, &batch[0].text, &lifecycle).await
                    } else {
                        joined.clear();
                        for line in &batch {
                            joined.push_str(&line.text);
                        }
                        write_wire_line(&mut writer, &joined, &lifecycle).await
                    };
                    if joined.capacity() > 4 * WIRE_WRITE_BATCH {
                        joined = String::new();
                    }
                    for line in batch.drain(..) {
                        drop(line.permit);
                        if let Some(written_tx) = line.written {
                            let _ = written_tx.send(delivered);
                        }
                    }
                    control_streak = 0;
                    if !delivered {
                        break;
                    }
                }
                WriterWake::Data(None) => data_open = false,
            }
        }
    })
}

pub(super) async fn stop_wire_writer(wire: WireSender, writer: JoinHandle<()>) {
    wire.lifecycle.cancel();
    drop(wire);
    let _ = writer.await;
}

pub(super) fn start_wire_writer<W>(
    writer: W,
    remote: bool,
    shutdown: CancellationToken,
    writer_finished: CancellationToken,
) -> (WireSender, JoinHandle<()>)
where
    W: AsyncWrite + Unpin + Send + 'static,
{
    let lifecycle = CancellationToken::new();
    let budget = Arc::new(Semaphore::new(WIRE_PERMIT_BUDGET));
    let (data_tx, data_rx) = mpsc::channel(WIRE_QUEUE_CAP);
    let (resync, resync_rx) = ResyncControl::new();
    let writer_resync = resync.clone();
    let wire = WireSender {
        remote,
        tx: data_tx,
        resync,
        budget,
        shutdown,
        lifecycle: lifecycle.clone(),
    };
    let writer_handle = spawn_wire_writer(
        writer,
        data_rx,
        writer_resync,
        resync_rx,
        lifecycle,
        writer_finished,
    );

    (wire, writer_handle)
}

#[cfg(test)]
#[path = "wire_tests.rs"]
pub(super) mod wire_tests;
