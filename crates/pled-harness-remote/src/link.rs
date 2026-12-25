//! The host's one outbound connection to the relay: dial, serve device slots, redial
//! with backoff. While the link is up nothing runs on a timer: the relay's pings are
//! answered by the WebSocket layer as frames are read.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use pled_harness_types::{REMOTE_MAX_DEVICES, RemoteLinkState};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_util::sync::CancellationToken;

use crate::error::RemoteError;
use crate::keys::{self, KeyPair};
use crate::relay_client::{self, Socket};
use crate::relay_wire::{
    DATA_HEADER, HostFrame, MAX_PAYLOAD, RelayFrame, Role, VERSION, close, endpoint,
    parse_relay_frame,
};
use crate::shared::{SessionSlot, Settings, Shared};
use crate::slot::{Acceptor, ConnOrigin, SessionSink, SlotEnv};

/// A link that stayed up this long counts as healthy: the next failure starts the
/// backoff over.
const STABLE_AFTER: Duration = Duration::from_secs(30);
/// Frames queued from a device towards its session.
const INBOUND_FRAMES: usize = 32;
/// Frames queued from every session towards the relay.
const OUTBOUND_FRAMES: usize = 64;
/// How long a closing link waits for its sessions to wind down.
const WIND_DOWN: Duration = Duration::from_secs(5);
/// How long the relay has to say `HELLO` after the upgrade (it sends it at once).
const HELLO_WITHIN: Duration = Duration::from_secs(10);
/// Close a silent host relay link so it redials promptly after half-open TCP drops.
const HOST_IDLE_DEAD: Duration = Duration::from_secs(65);
/// Upper bound on flushing a single frame over the host relay WebSocket.
const WS_WRITE_TIMEOUT: Duration = Duration::from_secs(15);

const REPLACED_DETAIL: &str = "another host with the same key took the relay room";

enum Ended {
    /// Settings changed or the host is shutting down: leave.
    Stop,
    /// The link failed; dial again after a backoff.
    Down(String),
    /// Another host with this key took the room (close code 4002): taking it back at once
    /// would start a tug of war, so the next dial waits the longest backoff.
    Replaced,
}

/// What the relay announced in its `HELLO`.
struct RoomLimits {
    max_devices: u8,
}

struct SlotHandle {
    tx: mpsc::Sender<Vec<u8>>,
    cancel: CancellationToken,
    generation: u64,
}

/// Keeps the link up for `settings` until they change or the host shuts down.
pub(crate) async fn run(
    shared: &Arc<Shared>,
    host: Arc<KeyPair>,
    acceptor: &Acceptor,
    settings_rx: &mut watch::Receiver<Settings>,
) {
    let settings = settings_rx.borrow_and_update().clone();
    let url = endpoint(&settings.relay_url, host.public(), Role::Host);
    let tls = relay_client::tls_config();
    let mut attempt = 0u32;
    loop {
        shared.set_link(RemoteLinkState::Connecting, None);
        let started = Instant::now();
        let ended = serve(shared, &host, acceptor, &url, &tls, settings_rx).await;
        let (reason, replaced) = match ended {
            Ended::Stop => return,
            Ended::Down(reason) => (reason, false),
            Ended::Replaced => (REPLACED_DETAIL.to_string(), true),
        };
        attempt = if started.elapsed() >= STABLE_AFTER {
            1
        } else {
            attempt + 1
        };
        if replaced {
            log::warn!(
                "remote: {REPLACED_DETAIL}: two daemons share this host key (a copied state \
                 directory?). Retrying in about a minute; that takes the room back from the other"
            );
        } else {
            log::warn!("remote: relay link down: {reason}");
        }
        shared.set_link(RemoteLinkState::Retrying, Some(reason));
        let delay = if replaced {
            relay_client::replaced_delay()
        } else {
            relay_client::backoff(attempt)
        };
        tokio::select! {
            () = tokio::time::sleep(delay) => {}
            _ = settings_rx.changed() => return,
            () = shared.shutdown.cancelled() => return,
        }
    }
}

async fn serve(
    shared: &Arc<Shared>,
    host: &Arc<KeyPair>,
    acceptor: &Acceptor,
    url: &str,
    tls: &Result<Arc<rustls::ClientConfig>, RemoteError>,
    settings_rx: &mut watch::Receiver<Settings>,
) -> Ended {
    let host_token = keys::host_auth_token(host.private());
    let connecting = relay_client::connect_with_host_token(url, tls, Some(host_token.as_str()));
    let mut socket = tokio::select! {
        () = shared.shutdown.cancelled() => return Ended::Stop,
        _ = settings_rx.changed() => return Ended::Stop,
        socket = connecting => match socket {
            Ok(socket) => socket,
            Err(RemoteError::Relay(reason)) => return Ended::Down(reason),
            Err(error) => return Ended::Down(error.to_string()),
        },
    };
    let limits = match await_hello(shared, &mut socket, settings_rx).await {
        Ok(limits) => limits,
        Err(ended) => {
            let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
            return ended;
        }
    };
    shared.set_link(RemoteLinkState::Connected, None);
    log::info!(
        "remote: joined the relay room (up to {} devices)",
        limits.max_devices
    );

    let (out_tx, mut out_rx) = mpsc::channel::<HostFrame>(OUTBOUND_FRAMES);
    let mut slots: HashMap<u8, SlotHandle> = HashMap::new();
    let mut tasks: JoinSet<(u8, u64)> = JoinSet::new();
    let mut last_rx = tokio::time::Instant::now();

    let ended = loop {
        tokio::select! {
            biased;
            () = shared.shutdown.cancelled() => break Ended::Stop,
            _ = settings_rx.changed() => break Ended::Stop,
            () = tokio::time::sleep_until(last_rx + HOST_IDLE_DEAD) => {
                break Ended::Down("relay link timed out (no keepalive)".into());
            }
            message = socket.next() => match message {
                None => break Ended::Down("the relay closed the connection".into()),
                Some(Err(error)) => break Ended::Down(error.to_string()),
                Some(Ok(Message::Close(frame))) => break closed(frame),
                Some(Ok(Message::Binary(bytes))) if bytes.len() <= MAX_PAYLOAD + DATA_HEADER => {
                    last_rx = tokio::time::Instant::now();
                    let frame = match parse_relay_frame(&bytes) {
                        Ok(frame) => frame,
                        Err(error) => break Ended::Down(format!("bad frame from the relay: {error}")),
                    };
                    let env = |slot: u8| SlotEnv {
                        shared: Arc::clone(shared),
                        host: Arc::clone(host),
                        acceptor: Arc::clone(acceptor),
                        out: SessionSink::Relay {
                            slot,
                            tx: out_tx.clone(),
                        },
                        origin: ConnOrigin::ExternalRemote,
                        silent_drop: false,
                    };
                    if let Err(error) = on_frame(shared, &limits, frame, &mut slots, &mut tasks, env, &mut socket, &mut out_rx).await {
                        break Ended::Down(error);
                    }
                }
                Some(Ok(Message::Text(_))) => {
                    break Ended::Down("unexpected text frame from the relay".into());
                }
                // Pings and pongs are handled by the socket layer; oversized frames are dropped.
                Some(Ok(_)) => {
                    last_rx = tokio::time::Instant::now();
                }
            },
            Some(message) = out_rx.recv() => {
                match tokio::time::timeout(
                    WS_WRITE_TIMEOUT,
                    socket.send(Message::Binary(message.encode())),
                )
                .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => break Ended::Down(error.to_string()),
                    Err(_) => break Ended::Down("relay write timed out".into()),
                }
            }
            Some(done) = tasks.join_next(), if !tasks.is_empty() => {
                if let Ok((slot, generation)) = done {
                    shared.unregister_session(SessionSlot::Relay(slot), generation);
                    // A session that ended by itself: flush queued data (e.g. refusal/close) before KICK.
                    if slots.get(&slot).is_some_and(|handle| handle.generation == generation) {
                        slots.remove(&slot);
                        if let Err(error) = drain_outbound(&mut out_rx, &mut socket).await {
                            break Ended::Down(error);
                        }
                        match tokio::time::timeout(
                            WS_WRITE_TIMEOUT,
                            socket.send(Message::Binary(HostFrame::Kick { slot }.encode())),
                        )
                        .await
                        {
                            Ok(Ok(())) => {}
                            Ok(Err(error)) => break Ended::Down(error.to_string()),
                            Err(_) => break Ended::Down("relay write timed out".into()),
                        }
                    }
                }
            }
        }
    };

    for handle in slots.values() {
        handle.cancel.cancel();
    }
    shared.cancel_relay_sessions();
    // The sessions say goodbye (a Close frame each) before the socket goes.
    let _ = tokio::time::timeout(WIND_DOWN, async {
        loop {
            tokio::select! {
                Some(message) = out_rx.recv() => {
                    let _ = socket.send(Message::Binary(message.encode())).await;
                }
                done = tasks.join_next() => if done.is_none() { break },
            }
        }
    })
    .await;
    tasks.abort_all();
    shared.clear_relay_sessions();
    let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
    ended
}

/// The relay's first frame is `HELLO`: its version and the room's device limit.
async fn await_hello(
    shared: &Arc<Shared>,
    socket: &mut Socket,
    settings_rx: &mut watch::Receiver<Settings>,
) -> Result<RoomLimits, Ended> {
    let waiting = tokio::time::timeout(HELLO_WITHIN, async {
        loop {
            match socket.next().await {
                None => return Err(Ended::Down("the relay closed the connection".into())),
                Some(Err(error)) => return Err(Ended::Down(error.to_string())),
                Some(Ok(Message::Close(frame))) => return Err(closed(frame)),
                Some(Ok(Message::Binary(bytes))) => {
                    return match parse_relay_frame(&bytes) {
                        Ok(RelayFrame::Hello {
                            version,
                            max_devices,
                        }) if version == VERSION && max_devices > 0 => Ok(RoomLimits {
                            max_devices: max_devices
                                .min(u8::try_from(REMOTE_MAX_DEVICES).unwrap_or(u8::MAX)),
                        }),
                        Ok(RelayFrame::Hello { version, .. }) if version != VERSION => {
                            Err(Ended::Down(format!(
                                "the relay speaks wire version {version}, this daemon {VERSION}"
                            )))
                        }
                        Ok(_) => Err(Ended::Down("the relay did not start with HELLO".into())),
                        Err(error) => {
                            Err(Ended::Down(format!("bad frame from the relay: {error}")))
                        }
                    };
                }
                Some(Ok(Message::Text(_))) => {
                    return Err(Ended::Down("unexpected text frame from the relay".into()));
                }
                Some(Ok(_)) => {}
            }
        }
    });
    tokio::select! {
        () = shared.shutdown.cancelled() => Err(Ended::Stop),
        _ = settings_rx.changed() => Err(Ended::Stop),
        hello = waiting => hello.unwrap_or_else(|_| Err(Ended::Down("the relay sent no HELLO".into()))),
    }
}

/// How a close frame from the relay ends the link; 4002 is another host replacing this one.
fn closed(frame: Option<CloseFrame>) -> Ended {
    let Some(frame) = frame else {
        return Ended::Down("the relay closed the connection".into());
    };
    if u16::from(frame.code) == close::REPLACED {
        return Ended::Replaced;
    }
    let reason = frame.reason.to_string();
    Ended::Down(if reason.is_empty() {
        "the relay closed the connection".into()
    } else {
        reason
    })
}

async fn drain_outbound(
    out_rx: &mut mpsc::Receiver<HostFrame>,
    socket: &mut Socket,
) -> Result<(), String> {
    while let Ok(message) = out_rx.try_recv() {
        tokio::time::timeout(
            WS_WRITE_TIMEOUT,
            socket.send(Message::Binary(message.encode())),
        )
        .await
        .map_err(|_| "relay write timed out".to_string())?
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn on_frame(
    shared: &Arc<Shared>,
    limits: &RoomLimits,
    frame: RelayFrame,
    slots: &mut HashMap<u8, SlotHandle>,
    tasks: &mut JoinSet<(u8, u64)>,
    env: impl FnOnce(u8) -> SlotEnv,
    socket: &mut Socket,
    out_rx: &mut mpsc::Receiver<HostFrame>,
) -> Result<(), String> {
    let slot = match &frame {
        RelayFrame::Hello { .. } => return Err("a second HELLO from the relay".into()),
        RelayFrame::Joined { slot } | RelayFrame::Left { slot } | RelayFrame::Data { slot, .. } => {
            *slot
        }
    };
    if slot >= limits.max_devices {
        return Err(format!(
            "the relay used slot {slot} of {}",
            limits.max_devices
        ));
    }
    match frame {
        RelayFrame::Hello { .. } => {}
        RelayFrame::Joined { .. } => {
            // Reap finished session tasks before enforcing the concurrent task bound.
            while let Some(done) = tasks.try_join_next() {
                if let Ok((done_slot, done_gen)) = done {
                    shared.unregister_session(SessionSlot::Relay(done_slot), done_gen);
                    if slots
                        .get(&done_slot)
                        .is_some_and(|handle| handle.generation == done_gen)
                    {
                        slots.remove(&done_slot);
                        drain_outbound(out_rx, socket).await?;
                        tokio::time::timeout(
                            WS_WRITE_TIMEOUT,
                            socket.send(Message::Binary(
                                HostFrame::Kick { slot: done_slot }.encode(),
                            )),
                        )
                        .await
                        .map_err(|_| "relay write timed out".to_string())?
                        .map_err(|error| error.to_string())?;
                    }
                }
            }
            let cap = usize::from(limits.max_devices);
            if tasks.len() >= cap.saturating_mul(2) {
                log::warn!("remote: session task cap reached, turning device slot {slot} away");
                return tokio::time::timeout(
                    WS_WRITE_TIMEOUT,
                    socket.send(Message::Binary(HostFrame::Kick { slot }.encode())),
                )
                .await
                .map_err(|_| "relay write timed out".to_string())?
                .map_err(|error| error.to_string());
            }
            let cancel = CancellationToken::new();
            let Some(generation) = shared.register_relay_session(slot, cancel.clone(), cap) else {
                log::warn!("remote: too many sessions, turning device slot {slot} away");
                return tokio::time::timeout(
                    WS_WRITE_TIMEOUT,
                    socket.send(Message::Binary(HostFrame::Kick { slot }.encode())),
                )
                .await
                .map_err(|_| "relay write timed out".to_string())?
                .map_err(|error| error.to_string());
            };
            let (tx, rx) = mpsc::channel(INBOUND_FRAMES);
            if let Some(old) = slots.insert(
                slot,
                SlotHandle {
                    tx,
                    cancel: cancel.clone(),
                    generation,
                },
            ) {
                old.cancel.cancel();
            }
            let env = env(slot);
            tasks.spawn(async move {
                crate::slot::run(env, SessionSlot::Relay(slot), generation, rx, cancel, None).await;
                (slot, generation)
            });
        }
        RelayFrame::Left { .. } => {
            if let Some(handle) = slots.remove(&slot) {
                handle.cancel.cancel();
            }
        }
        RelayFrame::Data { payload, .. } => {
            if let Some(handle) = slots.get(&slot)
                && handle.tx.try_send(payload.to_vec()).is_err()
            {
                // A device that outruns its session is cut off rather than buffered.
                log::warn!("remote: slot {slot} overran its queue; ending the session");
                handle.cancel.cancel();
            }
        }
    }
    Ok(())
}
