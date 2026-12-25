//! One device's session on the host: handshake (pairing or resume), then the pump
//! between the device's Noise frames and a plaintext stream the daemon serves as an
//! ordinary client connection.

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use tokio::io::DuplexStream;
use tokio::sync::{OwnedSemaphorePermit, mpsc};
use tokio_util::sync::CancellationToken;

use crate::error::RemoteError;
use crate::keys::{KeyPair, device_id, room_id};
use crate::noise::{
    Kind, Mode, REPLY_OK, REPLY_REFUSED, Received, Transport, host_begin_pair, host_resume,
};
use crate::pump;
use crate::relay_wire::HostFrame;
use crate::shared::{PairCommitError, SessionSlot, Shared, unix_now};

/// Limits concurrent CPU-heavy Noise handshake operations across all slots.
const HANDSHAKE_CPU_CONCURRENCY: usize = 4;
static HANDSHAKE_CPU: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(HANDSHAKE_CPU_CONCURRENCY);

/// How long a device may take over one step of the handshake.
pub(crate) const HANDSHAKE_STEP: Duration = Duration::from_secs(10);
/// Buffer between the pump and the daemon's connection, each way.
const STREAM_BYTES: usize = 256 * 1024;
/// How long the daemon's connection gets to wind down after its stream ends.
const WIND_DOWN: Duration = Duration::from_secs(5);
/// Frames queued from a pump towards the transport writer.
const OUTBOUND_FRAMES: usize = 32;

/// Which transport carried an authenticated session into the daemon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnOrigin {
    /// Direct loopback TCP listener (`tcp://127.0.0.1:<port>`).
    LocalTcp,
    /// Outbound relay link (`wss://` / `ws://`).
    ExternalRemote,
}

/// Who is on the other end of a session handed to the daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerInfo {
    pub device_id: String,
    pub device_name: String,
    pub origin: ConnOrigin,
}

/// Takes a session's plaintext stream and serves it; resolves when the connection ends.
pub type Acceptor = Arc<dyn Fn(DuplexStream, PeerInfo) -> BoxFuture<'static, ()> + Send + Sync>;

#[derive(Clone)]
pub(crate) enum SessionSink {
    Relay {
        slot: u8,
        tx: mpsc::Sender<HostFrame>,
    },
    Local(mpsc::Sender<Vec<u8>>),
}

impl SessionSink {
    async fn send(&self, frame: Vec<u8>) -> bool {
        match self {
            Self::Relay { slot, tx } => tx.send(data(*slot, frame)).await.is_ok(),
            Self::Local(tx) => tx.send(frame).await.is_ok(),
        }
    }
}

pub(crate) struct SlotEnv {
    pub shared: Arc<Shared>,
    pub host: Arc<KeyPair>,
    pub acceptor: Acceptor,
    pub out: SessionSink,
    pub origin: ConnOrigin,
    /// When true, unauthenticated failures and refusals drop immediately with zero bytes written.
    pub silent_drop: bool,
}

struct Established {
    transport: Transport,
    device: String,
    name: String,
}

enum Handshake {
    Done(Box<Established>),
    /// Ended without a session (the reason is logged; the device may have been told).
    Over,
}

/// Runs one slot handshake and, if authenticated, pumps plaintext until the session ends.
/// Returns `true` if a session was authenticated and served.
pub(crate) async fn run(
    env: SlotEnv,
    slot: SessionSlot,
    generation: u64,
    mut inbound: mpsc::Receiver<Vec<u8>>,
    cancel: CancellationToken,
    handshake_permit: Option<OwnedSemaphorePermit>,
) -> bool {
    let established = match handshake(&env, slot, &mut inbound, &cancel).await {
        Handshake::Done(established) => *established,
        Handshake::Over => return false,
    };
    drop(handshake_permit);
    let Established {
        transport,
        device,
        name,
    } = established;
    if !env.shared.bind_device(slot, generation, &device) {
        log::info!("remote: device {device} was revoked during its handshake");
        return false;
    }
    let now = unix_now();
    if let Err(error) = env
        .shared
        .with_devices(|devices| devices.touch(&device, now))
    {
        log::warn!("remote: could not record {device}'s visit: {error}");
    }
    if cancel.is_cancelled() {
        return false;
    }
    env.shared.publish();
    log::info!("remote: device {name} ({device}) connected");

    let (daemon_end, pump_end) = tokio::io::duplex(STREAM_BYTES);
    let connection = tokio::spawn((env.acceptor)(
        daemon_end,
        PeerInfo {
            device_id: device.clone(),
            device_name: name.clone(),
            origin: env.origin,
        },
    ));
    let (frames_tx, mut frames_rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_FRAMES);
    let out = env.out.clone();
    let forward = tokio::spawn(async move {
        while let Some(frame) = frames_rx.recv().await {
            if !out.send(frame).await {
                break;
            }
        }
    });

    let end = pump::run(transport, pump_end, inbound, frames_tx, cancel).await;
    log::info!("remote: device {name} ({device}) disconnected: {end}");

    // The pump dropped its stream end: the daemon's connection sees EOF and finishes.
    let connection_abort = connection.abort_handle();
    if tokio::time::timeout(WIND_DOWN, connection).await.is_err() {
        connection_abort.abort();
    }
    let _ = forward.await;
    let now = unix_now();
    if let Err(error) = env
        .shared
        .with_devices(|devices| devices.touch(&device, now))
    {
        log::warn!("remote: could not record {device}'s visit: {error}");
    }
    true
}

/// Waits for the device's next frame; `None` on timeout, cancellation or a closed link.
async fn next_frame(
    inbound: &mut mpsc::Receiver<Vec<u8>>,
    cancel: &CancellationToken,
) -> Option<Vec<u8>> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => None,
        frame = tokio::time::timeout(HANDSHAKE_STEP, inbound.recv()) => frame.ok().flatten(),
    }
}

async fn send(env: &SlotEnv, frame: Vec<u8>) -> bool {
    env.out.send(frame).await
}

fn data(slot: u8, frame: Vec<u8>) -> HostFrame {
    HostFrame::Data {
        slot,
        payload: frame.into(),
    }
}

fn reply(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 1);
    out.push(tag);
    out.extend_from_slice(body);
    out
}

async fn refuse(env: &SlotEnv, slot: SessionSlot, reason: &str) -> Handshake {
    log::info!("remote: refused a session on slot {slot:?}: {reason}");
    if !env.silent_drop {
        let _ = send(env, reply(REPLY_REFUSED, reason.as_bytes())).await;
    }
    Handshake::Over
}

async fn handshake(
    env: &SlotEnv,
    slot: SessionSlot,
    inbound: &mut mpsc::Receiver<Vec<u8>>,
    cancel: &CancellationToken,
) -> Handshake {
    let Some(first) = next_frame(inbound, cancel).await else {
        return Handshake::Over;
    };
    let Some((mode, msg1)) = first
        .split_first()
        .and_then(|(byte, rest)| Mode::from_byte(*byte).map(|mode| (mode, rest)))
    else {
        return refuse(env, slot, "unrecognised hello").await;
    };
    let room = room_id(env.host.public());
    match mode {
        Mode::Resume => resume(env, slot, &room, msg1, inbound, cancel).await,
        Mode::Pair => pair(env, slot, &room, msg1, inbound, cancel).await,
    }
}

async fn run_handshake_cpu<T, F>(
    cancel: &CancellationToken,
    work: F,
) -> Option<Result<T, RemoteError>>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, RemoteError> + Send + 'static,
{
    let permit = tokio::select! {
        biased;
        () = cancel.cancelled() => return None,
        permit = HANDSHAKE_CPU.acquire() => permit.ok()?,
    };
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .ok()
}

async fn resume(
    env: &SlotEnv,
    slot: SessionSlot,
    room: &[u8; 16],
    msg1: &[u8],
    inbound: &mut mpsc::Receiver<Vec<u8>>,
    cancel: &CancellationToken,
) -> Handshake {
    let known = env.shared.with_devices(|devices| devices.public_keys());
    let host = Arc::clone(&env.host);
    let room_copy = *room;
    let known_for_cpu = known.clone();
    let msg1_owned = msg1.to_vec();
    let Some(resume_result) = run_handshake_cpu(cancel, move || {
        host_resume(&host, &room_copy, &known_for_cpu, &msg1_owned).map_err(Into::into)
    })
    .await
    else {
        return Handshake::Over;
    };
    let resumed = match resume_result {
        Ok(Some(resumed)) => resumed,
        Ok(None) => return refuse(env, slot, "unknown device").await,
        Err(error) => {
            log::info!("remote: resume handshake failed: {error}");
            return refuse(env, slot, "handshake failed").await;
        }
    };
    let (device, name) = {
        let Some(public) = known.get(resumed.index) else {
            return Handshake::Over;
        };
        let id = device_id(public);
        let name = env
            .shared
            .with_devices(|devices| devices.get(&id).map(|d| d.name.clone()));
        let Some(name) = name else {
            return refuse(env, slot, "unknown device").await;
        };
        (id, name)
    };
    if !send(env, reply(REPLY_OK, &resumed.reply)).await {
        return Handshake::Over;
    }
    // The device's hello can be a replay of one the relay kept; only the real device
    // can answer with a message of the fresh session key.
    let mut transport = resumed.transport;
    let Some(first) = next_frame(inbound, cancel).await else {
        return Handshake::Over;
    };
    if !matches!(transport.open(&first), Ok(Received::Ready)) {
        log::info!("remote: a resume hello was not followed by the device's ready message");
        return Handshake::Over;
    }
    Handshake::Done(Box::new(Established {
        transport,
        device,
        name,
    }))
}

async fn pair(
    env: &SlotEnv,
    slot: SessionSlot,
    room: &[u8; 16],
    msg1: &[u8],
    inbound: &mut mpsc::Receiver<Vec<u8>>,
    cancel: &CancellationToken,
) -> Handshake {
    let open = env
        .shared
        .with_pairing(|book| book.offer(unix_now()).is_some());
    if !open {
        return refuse(env, slot, "no pairing is open").await;
    }
    let host = Arc::clone(&env.host);
    let room_copy = *room;
    let msg1_owned = msg1.to_vec();
    let Some(begin_result) = run_handshake_cpu(cancel, move || {
        host_begin_pair(&host, &room_copy, &msg1_owned).map_err(Into::into)
    })
    .await
    else {
        return Handshake::Over;
    };
    let (responder, msg2) = match begin_result {
        Ok(started) => started,
        Err(error) => {
            log::info!("remote: pairing hello failed: {error}");
            return refuse(env, slot, "handshake failed").await;
        }
    };
    if !send(env, reply(REPLY_OK, &msg2)).await {
        return Handshake::Over;
    }
    let Some(msg3) = next_frame(inbound, cancel).await else {
        return Handshake::Over;
    };
    // The offer id and secret are read again: the offer may have been spent, withdrawn,
    // replaced or expired while this device took its time.
    let Some((offer_id, secret)) = env.shared.with_pairing(|book| book.offer(unix_now())) else {
        log::info!("remote: the pairing offer closed during a handshake");
        return Handshake::Over;
    };
    let Some(finish_result) = run_handshake_cpu(cancel, move || {
        responder.finish(&msg3, &secret).map_err(Into::into)
    })
    .await
    else {
        return Handshake::Over;
    };
    let (mut transport, hello) = match finish_result {
        Ok(done) => done,
        Err(error) => {
            log::info!("remote: pairing handshake failed (wrong secret?): {error}");
            env.shared
                .with_pairing(|book| book.failed_matching(offer_id));
            env.shared.publish();
            return Handshake::Over;
        }
    };
    let now = unix_now();
    let record = match env
        .shared
        .commit_pairing(offer_id, &hello.name, &hello.public, now)
    {
        Ok(record) => record,
        Err(PairCommitError::OfferClosed) => {
            log::info!("remote: the pairing offer was spent by another handshake");
            if !env.silent_drop
                && let Ok(frame) =
                    transport.seal_control(Kind::Close, "the pairing offer was closed")
            {
                let _ = send(env, frame).await;
            }
            return Handshake::Over;
        }
        Err(PairCommitError::Device(error)) => {
            // The offer stays open: the user can make room and the device can retry.
            let reason = match &error {
                RemoteError::PairingRefused(reason) => reason.clone(),
                other => other.to_string(),
            };
            log::warn!("remote: could not store a new device: {error}");
            if !env.silent_drop
                && let Ok(frame) = transport.seal_control(Kind::Close, &reason)
            {
                let _ = send(env, frame).await;
            }
            return Handshake::Over;
        }
    };
    let paired = match transport.seal_control(Kind::Paired, "") {
        Ok(frame) => frame,
        Err(_) => return Handshake::Over,
    };
    if !send(env, paired).await {
        return Handshake::Over;
    }
    log::info!("remote: paired device {} ({})", record.name, record.id());
    Handshake::Done(Box::new(Established {
        transport,
        device: record.id(),
        name: record.name,
    }))
}
