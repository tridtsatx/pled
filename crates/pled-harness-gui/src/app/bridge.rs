//! Dedicated Tokio runtime thread (`BridgeRuntime`) and daemon connection bridge
//! (`DaemonBridge`) feeding `pled-harness-client` into GPUI's single foreground task.
//!
//! Threading & wakeup model:
//! - [`BridgeRuntime`] owns one named OS thread (`"pled-daemon-bridge"`) running a
//!   `current_thread` Tokio runtime parked inside `block_on(stop_rx)` so its I/O reactor,
//!   timer wheel, and spawned tasks are actively driven from startup until shutdown.
//! - [`crate::run`] holds `bridge_runtime.enter()` on the GPUI main thread for the entire
//!   lifetime of `application().run(...)`. Every `tokio::spawn`, `tokio::task::spawn_blocking`,
//!   and `Handle::try_current()` invoked inside `pled-harness-app` reducers/cache writes therefore
//!   lands on the bridge runtime without per-call guards.
//! - [`DaemonBridge`] spawns `run_bridge_loop` onto that same runtime (zero extra threads),
//!   multiplexing `Client::connect` / `EventReceiver::recv()` / `bg_rx.recv()` into one
//!   bounded channel (backpressure, see `UI_QUEUE_CAPACITY`) awaited by GPUI's single
//!   foreground pump task (`zero idle timers`).

use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use gpui::{AppContext, AsyncApp, Entity, Task};
use pled_harness_client::{Client, ClientEvent, ClientOptions, EventReceiver};
use tokio::runtime::{Builder, EnterGuard, Handle};
use tokio::sync::{mpsc, oneshot};

use super::hooks::GuiBg;
use super::{AppModel, GuiAppError};
use crate::remote::RemoteHost;

/// Upper bound on bridge messages folded in a single GPUI turn before yielding to paint.
pub const MAX_PUMP_BATCH: usize = 64;

/// Bridge → GPUI queue bound: two pump batches. When the GUI stops draining
/// (a long paint, a stalled foreground thread) the bridge parks on the full
/// queue and stops reading the client's [`EventReceiver`]. That queue is the
/// one built to absorb a slow consumer: it merges consecutive text/reasoning
/// deltas of an item, keeps only the latest
/// global status, and sheds only deltas (with a resync from the daemon's seq).
/// A final state or a permission request is never shed silently: if those
/// alone overflow its cap, the stream ends with `Disconnected`.
/// An unbounded hop here drained that queue as fast as it filled, so none of
/// it applied and memory grew without limit instead.
const UI_QUEUE_CAPACITY: usize = MAX_PUMP_BATCH * 2;

/// Maximum time shutdown waits for `close_client` or blocking cache writes before exiting.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Message crossing from the daemon bridge task into GPUI's foreground pump task.
#[allow(clippy::large_enum_variant)]
pub enum BridgeMsg {
    Connected {
        client: Arc<Client>,
    },
    ConnectFailed(String),
    ClientEvent(ClientEvent),
    Bg(Box<GuiBg>),
    /// One-shot wake fired only after `RESYNC_DEBOUNCE_MS` when a seq-gap resync was debounced.
    ResyncDue,
}

/// Dedicated OS thread driving a `current_thread` Tokio runtime for the GUI's entire lifetime.
///
/// The GPUI main thread holds [`Self::enter`] across `application().run(...)`, drops the
/// guard once GPUI returns, and calls [`Self::shutdown`] to drain blocking tasks and join
/// the driver thread cleanly.
pub struct BridgeRuntime {
    handle: Handle,
    stop_tx: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl BridgeRuntime {
    /// Spawns the `"pled-daemon-bridge"` driver thread and waits for its Tokio [`Handle`].
    pub fn start() -> Result<Self, GuiAppError> {
        let (handle_tx, handle_rx) = std_mpsc::sync_channel::<Result<Handle, String>>(1);
        let (stop_tx, stop_rx) = oneshot::channel::<()>();

        let thread = thread::Builder::new()
            .name("pled-daemon-bridge".to_owned())
            .spawn(move || {
                let runtime = match Builder::new_current_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = handle_tx.send(Err(err.to_string()));
                        return;
                    }
                };
                if handle_tx.send(Ok(runtime.handle().clone())).is_err() {
                    return;
                }
                runtime.block_on(async move {
                    let _ = stop_rx.await;
                });
                runtime.shutdown_timeout(SHUTDOWN_TIMEOUT);
            })
            .map_err(|err| GuiAppError::RuntimeInit(err.to_string()))?;

        let handle = handle_rx
            .recv()
            .map_err(|_| GuiAppError::RuntimeInit("bridge thread exited before init".to_owned()))?
            .map_err(GuiAppError::RuntimeInit)?;

        Ok(Self {
            handle,
            stop_tx: Some(stop_tx),
            thread: Some(thread),
        })
    }

    /// Returns the runtime [`Handle`] for spawning async/blocking work on the bridge thread.
    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    /// Enters this runtime's context on the calling thread until the returned guard is dropped.
    pub fn enter(&self) -> EnterGuard<'_> {
        self.handle.enter()
    }

    /// Signals the driver thread to exit `block_on`, drains tasks up to [`SHUTDOWN_TIMEOUT`],
    /// and joins the thread. Must be called after any [`EnterGuard`] on this thread is dropped.
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for BridgeRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Handle to the running daemon bridge task spawned on [`BridgeRuntime`].
pub struct DaemonBridge {
    rt_handle: Handle,
    ui_tx: mpsc::Sender<BridgeMsg>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    done_rx: Option<std_mpsc::Receiver<()>>,
}

impl DaemonBridge {
    /// Spawns `run_bridge_loop` on `rt_handle`, initiates `Client::connect(opts)` (or the relay
    /// link to `remote`), and returns the bridge handle plus the UI-side receiver for the single
    /// foreground pump task.
    pub fn start(
        rt_handle: Handle,
        opts: ClientOptions,
        remote: Option<RemoteHost>,
        bg_rx: mpsc::UnboundedReceiver<GuiBg>,
    ) -> (Self, mpsc::Receiver<BridgeMsg>) {
        let (ui_tx, ui_rx) = mpsc::channel::<BridgeMsg>(UI_QUEUE_CAPACITY);
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let (done_tx, done_rx) = std_mpsc::sync_channel::<()>(1);

        let ui_tx_task = ui_tx.clone();
        rt_handle.spawn(async move {
            run_bridge_loop(opts, remote, bg_rx, ui_tx_task, shutdown_rx).await;
            let _ = done_tx.send(());
        });

        (
            Self {
                rt_handle,
                ui_tx,
                shutdown_tx: Some(shutdown_tx),
                done_rx: Some(done_rx),
            },
            ui_rx,
        )
    }

    /// Returns the Tokio runtime handle backing this bridge.
    pub fn handle(&self) -> &Handle {
        &self.rt_handle
    }

    /// Schedules a single one-shot [`BridgeMsg::ResyncDue`] after `delay_ms`.
    /// Never armed while idle — only used when `take_resync_request` is inside its debounce window.
    pub fn schedule_resync_wake(&self, delay_ms: u64) {
        let tx = self.ui_tx.clone();
        self.rt_handle.spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            let _ = tx.send(BridgeMsg::ResyncDue).await;
        });
    }

    /// Signals the bridge task to close the daemon connection and waits (using `std::sync::mpsc`,
    /// safe while `Handle::enter()` is held on the main thread) up to [`SHUTDOWN_TIMEOUT`].
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(rx) = self.done_rx.take() {
            let _ = rx.recv_timeout(SHUTDOWN_TIMEOUT);
        }
    }
}

impl Drop for DaemonBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The local daemon over its socket (spawned when the options allow), or a paired host through
/// the relay.
async fn dial(
    opts: ClientOptions,
    remote: Option<RemoteHost>,
) -> Result<(Client, EventReceiver), String> {
    match remote {
        Some(host) => host
            .connect(&opts.app_version)
            .await
            .map_err(|err| format!("{}: {err}", host.name())),
        None => Client::connect(opts).await.map_err(|err| err.to_string()),
    }
}

/// Hands `msg` to the GPUI pump, waiting while its queue is full — the
/// backpressure that keeps a stalled GUI from growing memory here. Shutdown
/// still wins while waiting. `false`: stop the bridge (shutdown, or the pump
/// is gone).
async fn forward(
    ui_tx: &mpsc::Sender<BridgeMsg>,
    msg: BridgeMsg,
    shutdown_rx: &mut oneshot::Receiver<()>,
) -> bool {
    tokio::select! {
        sent = ui_tx.send(msg) => sent.is_ok(),
        _ = shutdown_rx => false,
    }
}

async fn run_bridge_loop(
    opts: ClientOptions,
    remote: Option<RemoteHost>,
    mut bg_rx: mpsc::UnboundedReceiver<GuiBg>,
    ui_tx: mpsc::Sender<BridgeMsg>,
    mut shutdown_rx: oneshot::Receiver<()>,
) {
    // Allow startup background work (e.g. disk cache load) to flow even while the connect runs.
    let connect_fut = dial(opts, remote);
    tokio::pin!(connect_fut);

    let connected = loop {
        tokio::select! {
            res = &mut connect_fut => break res,
            bg = bg_rx.recv() => {
                if let Some(msg) = bg
                    && !forward(&ui_tx, BridgeMsg::Bg(Box::new(msg)), &mut shutdown_rx).await
                {
                    return;
                }
            }
            _ = &mut shutdown_rx => return,
        }
    };

    let (client, mut events) = match connected {
        Ok(pair) => pair,
        Err(err) => {
            log::error!("daemon connect failed: {err}");
            if !forward(&ui_tx, BridgeMsg::ConnectFailed(err), &mut shutdown_rx).await {
                return;
            }
            // Keep forwarding any local background jobs (config saves, cache loads) until shutdown.
            loop {
                tokio::select! {
                    bg = bg_rx.recv() => {
                        let Some(msg) = bg else { break };
                        if !forward(&ui_tx, BridgeMsg::Bg(Box::new(msg)), &mut shutdown_rx).await {
                            break;
                        }
                    }
                    _ = &mut shutdown_rx => break,
                }
            }
            return;
        }
    };

    let client = Arc::new(client);
    let connected = BridgeMsg::Connected {
        client: Arc::clone(&client),
    };
    if !forward(&ui_tx, connected, &mut shutdown_rx).await {
        close_client(client).await;
        return;
    }

    loop {
        tokio::select! {
            ev = events.recv() => {
                let Some(client_ev) = ev else { break };
                if !forward(&ui_tx, BridgeMsg::ClientEvent(client_ev), &mut shutdown_rx).await {
                    break;
                }
            }
            bg = bg_rx.recv() => {
                let Some(bg_msg) = bg else { break };
                if !forward(&ui_tx, BridgeMsg::Bg(Box::new(bg_msg)), &mut shutdown_rx).await {
                    break;
                }
            }
            _ = &mut shutdown_rx => break,
        }
    }

    drop(events);
    close_client(client).await;
}

async fn close_client(client: Arc<Client>) {
    match Arc::try_unwrap(client) {
        Ok(inner) => inner.close().await,
        Err(shared) => {
            // Brief yield to let the UI thread drop its Arc when shutting down.
            tokio::task::yield_now().await;
            match Arc::try_unwrap(shared) {
                Ok(inner) => inner.close().await,
                Err(still_shared) => {
                    log::debug!(
                        "bridge shutdown: dropping client with {} extra ref(s)",
                        Arc::strong_count(&still_shared).saturating_sub(1)
                    );
                    drop(still_shared);
                }
            }
        }
    }
}

/// Spawns the **single** foreground GPUI task that awaits [`BridgeMsg`] items from the daemon
/// bridge and folds bounded batches into `app` with zero idle polling or timers.
pub fn spawn_foreground_pump(
    app: Entity<AppModel>,
    mut ui_rx: mpsc::Receiver<BridgeMsg>,
    cx: &mut gpui::App,
) -> Task<()> {
    cx.spawn(async move |cx: &mut AsyncApp| {
        let mut batch = Vec::with_capacity(16);
        while let Some(first) = ui_rx.recv().await {
            batch.clear();
            batch.push(first);
            while batch.len() < MAX_PUMP_BATCH {
                match ui_rx.try_recv() {
                    Ok(next) => batch.push(next),
                    Err(_) => break,
                }
            }
            let drained = std::mem::take(&mut batch);
            cx.update_entity(&app, |model, cx| {
                model.apply_bridge_batch(drained, cx);
            });
        }
    })
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod bridge_tests;
