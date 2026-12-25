//! Loopback TCP listener for local Noise-encrypted sessions (`tcp://127.0.0.1:<port>`).
//!
//! Shares the exact same [`Shared`] state (`host_key`, [`PairingBook`], devices,
//! [`Acceptor`]) as the outbound relay link, but accepts connections directly on a
//! validated loopback socket with zero WebSocket framing and silent drops on any error
//! or unauthenticated failure.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::error::RemoteError;
use crate::keys::KeyPair;
use crate::shared::{SessionSlot, Shared};
use crate::slot::{Acceptor, ConnOrigin, SessionSink, SlotEnv};
use crate::tcp_frame;

/// Maximum simultaneous loopback TCP connections (including handshakes).
pub const MAX_LOCAL_CONNS: usize = 8;
/// Maximum simultaneous Noise handshakes in flight on the loopback listener.
pub const MAX_CONCURRENT_LOCAL_HANDSHAKES: usize = 2;
/// Per-step handshake timeout matching [`crate::slot::HANDSHAKE_STEP`].
pub const HANDSHAKE_STEP: Duration = crate::slot::HANDSHAKE_STEP;

const INBOUND_FRAMES: usize = 32;
const OUTBOUND_FRAMES: usize = 32;
/// Maximum wait for an authenticated session's final `Close` notice to flush.
const CLOSE_FLUSH: Duration = Duration::from_millis(500);

/// A pre-bound nonblocking loopback listener ready to be adopted by the async task.
pub(crate) struct BoundListener {
    pub listener: std::net::TcpListener,
    pub addr: SocketAddr,
    pub setting: String,
}

/// Validates `addr` as loopback-only and binds a nonblocking std listener synchronously.
pub(crate) fn bind_std(addr: &str) -> Result<BoundListener, RemoteError> {
    let parsed = pled_harness_types::validate_local_listen(addr)
        .map_err(|reason| RemoteError::Invalid(reason.into()))?;
    let listener = std::net::TcpListener::bind(parsed)
        .map_err(|err| RemoteError::io(format!("bind local listener {parsed}"), err))?;
    listener
        .set_nonblocking(true)
        .map_err(|err| RemoteError::io("set local listener nonblocking", err))?;
    let bound = listener
        .local_addr()
        .map_err(|err| RemoteError::io("read local listener address", err))?;
    Ok(BoundListener {
        listener,
        addr: bound,
        setting: addr.to_string(),
    })
}

/// Runs the loopback listener supervisor until `shared.shutdown` is cancelled.
pub(crate) async fn run(
    shared: Arc<Shared>,
    acceptor: Acceptor,
    mut initial: Option<BoundListener>,
    mut settings_rx: watch::Receiver<Option<String>>,
) {
    loop {
        if shared.shutdown.is_cancelled() {
            shared.set_local_addr(None);
            return;
        }
        let current = settings_rx.borrow_and_update().clone();
        let bound = if let Some(prebound) = initial.take() {
            if current.as_deref() == Some(prebound.setting.as_str()) {
                Some(prebound)
            } else {
                drop(prebound);
                bind_setting(current.as_deref())
            }
        } else {
            bind_setting(current.as_deref())
        };

        if let Some(bound) = bound {
            match (TcpListener::from_std(bound.listener), shared.identity()) {
                (Ok(listener), Ok(host)) => {
                    shared.set_local_addr(Some(bound.addr));
                    log::info!("remote: local loopback listener bound on {}", bound.addr);
                    accept_loop(
                        &shared,
                        &host,
                        &acceptor,
                        listener,
                        &current,
                        &mut settings_rx,
                    )
                    .await;
                    shared.set_local_addr(None);
                    if shared.shutdown.is_cancelled() {
                        return;
                    }
                    continue;
                }
                (Err(err), _) => {
                    log::error!(
                        "remote: failed to adopt local listener {}: {err}",
                        bound.addr
                    );
                    shared.set_local_addr(None);
                }
                (_, Err(err)) => {
                    log::error!("remote: no host key for local listener: {err}");
                    shared.set_local_addr(None);
                }
            }
        } else {
            shared.set_local_addr(None);
        }

        tokio::select! {
            changed = settings_rx.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            () = shared.shutdown.cancelled() => return,
        }
    }
}

fn bind_setting(setting: Option<&str>) -> Option<BoundListener> {
    let raw = setting?;
    match bind_std(raw) {
        Ok(bound) => Some(bound),
        Err(err) => {
            log::error!("remote: local listener disabled ({raw}): {err}");
            None
        }
    }
}

async fn accept_loop(
    shared: &Arc<Shared>,
    host: &Arc<KeyPair>,
    acceptor: &Acceptor,
    listener: TcpListener,
    current_setting: &Option<String>,
    settings_rx: &mut watch::Receiver<Option<String>>,
) {
    let conn_sem = Arc::new(Semaphore::new(MAX_LOCAL_CONNS));
    let hs_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_LOCAL_HANDSHAKES));
    let listener_cancel = CancellationToken::new();
    let mut tasks = JoinSet::new();

    loop {
        tokio::select! {
            biased;
            () = shared.shutdown.cancelled() => break,
            changed = settings_rx.changed() => {
                if changed.is_err() || *settings_rx.borrow_and_update() != *current_setting {
                    break;
                }
            }
            accepted = listener.accept() => {
                let stream = match accepted {
                    Ok((stream, _peer)) => stream,
                    Err(err) => {
                        log::debug!("remote: local accept failed: {err}");
                        continue;
                    }
                };
                let Ok(conn_permit) = Arc::clone(&conn_sem).try_acquire_owned() else {
                    drop(stream);
                    continue;
                };
                if stream.set_nodelay(true).is_err() {
                    drop(stream);
                    continue;
                }
                let Ok(hs_permit) = Arc::clone(&hs_sem).try_acquire_owned() else {
                    drop(stream);
                    continue;
                };
                let session_cancel = listener_cancel.child_token();
                let Some((slot_key, generation)) =
                    shared.register_local_session(session_cancel.clone(), MAX_LOCAL_CONNS)
                else {
                    drop(stream);
                    continue;
                };
                tasks.spawn(serve_tcp_conn(
                    Arc::clone(shared),
                    Arc::clone(host),
                    Arc::clone(acceptor),
                    stream,
                    slot_key,
                    generation,
                    session_cancel,
                    conn_permit,
                    hs_permit,
                ));
            }
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
        }
    }

    listener_cancel.cancel();
    shared.cancel_local_sessions();
    while tasks.join_next().await.is_some() {}
    shared.clear_local_sessions();
}

#[allow(clippy::too_many_arguments)]
async fn serve_tcp_conn(
    shared: Arc<Shared>,
    host: Arc<KeyPair>,
    acceptor: Acceptor,
    stream: TcpStream,
    slot_key: SessionSlot,
    generation: u64,
    session_cancel: CancellationToken,
    _conn_permit: OwnedSemaphorePermit,
    hs_permit: OwnedSemaphorePermit,
) {
    let (mut reader, mut writer) = stream.into_split();
    let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>(INBOUND_FRAMES);
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_FRAMES);
    let io_cancel = CancellationToken::new();

    let read_cancel = io_cancel.clone();
    let read_task = tokio::spawn(async move {
        loop {
            let frame = tokio::select! {
                biased;
                () = read_cancel.cancelled() => break,
                // Cancel-safe here because `read_cancel` breaks the loop and drops the socket.
                result = tcp_frame::read_frame(&mut reader) => match result {
                    Ok(frame) => frame,
                    Err(_) => break,
                },
            };
            if in_tx.send(frame).await.is_err() {
                break;
            }
        }
        read_cancel.cancel();
    });

    let write_cancel = io_cancel.clone();
    let mut write_task = tokio::spawn(async move {
        loop {
            let frame = tokio::select! {
                biased;
                () = write_cancel.cancelled() => break,
                maybe = out_rx.recv() => match maybe {
                    Some(frame) => frame,
                    None => break,
                },
            };
            if tcp_frame::write_frame(&mut writer, &frame).await.is_err() {
                break;
            }
        }
        let _ = writer.shutdown().await;
        write_cancel.cancel();
    });

    let env = SlotEnv {
        shared: Arc::clone(&shared),
        host,
        acceptor,
        out: SessionSink::Local(out_tx),
        origin: ConnOrigin::LocalTcp,
        silent_drop: true,
    };
    let authenticated = crate::slot::run(
        env,
        slot_key,
        generation,
        in_rx,
        session_cancel,
        Some(hs_permit),
    )
    .await;
    if authenticated {
        let _ = tokio::time::timeout(CLOSE_FLUSH, &mut write_task).await;
    }
    io_cancel.cancel();
    read_task.abort();
    write_task.abort();
    let _ = read_task.await;
    let _ = write_task.await;
    shared.unregister_session(slot_key, generation);
}
