//! One device's session on the host: handshake (pairing or resume), then the pump
//! between the device's Noise frames and a plaintext stream the daemon serves as an
//! ordinary client connection.

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::error::RemoteError;
use crate::keys::{KeyPair, device_id, room_id};
use crate::noise::{
    Kind, Mode, REPLY_OK, REPLY_REFUSED, Received, Transport, host_begin_pair, host_resume,
};
use crate::pump;
use crate::relay_wire::HostFrame;
use crate::shared::{Shared, unix_now};

/// How long a device may take over one step of the handshake.
const HANDSHAKE_STEP: Duration = Duration::from_secs(10);
/// Buffer between the pump and the daemon's connection, each way.
const STREAM_BYTES: usize = 256 * 1024;
/// How long the daemon's connection gets to wind down after its stream ends.
const WIND_DOWN: Duration = Duration::from_secs(5);
/// Frames queued from a pump towards the relay writer.
const OUTBOUND_FRAMES: usize = 32;

/// Who is on the other end of a session handed to the daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerInfo {
    pub device_id: String,
    pub device_name: String,
}

/// Takes a session's plaintext stream and serves it; resolves when the connection ends.
pub type Acceptor = Arc<dyn Fn(DuplexStream, PeerInfo) -> BoxFuture<'static, ()> + Send + Sync>;

pub(crate) struct SlotEnv {
    pub shared: Arc<Shared>,
    pub host: Arc<KeyPair>,
    pub acceptor: Acceptor,
    pub out: mpsc::Sender<HostFrame>,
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

pub(crate) async fn run(
    env: SlotEnv,
    slot: u8,
    mut inbound: mpsc::Receiver<Vec<u8>>,
    cancel: CancellationToken,
) {
    let established = match handshake(&env, slot, &mut inbound, &cancel).await {
        Handshake::Done(established) => *established,
        Handshake::Over => return,
    };
    let Established {
        transport,
        device,
        name,
    } = established;
    if !env.shared.bind_device(slot, &device) {
        log::info!("remote: device {device} was revoked during its handshake");
        return;
    }
    let now = unix_now();
    if let Err(error) = env
        .shared
        .with_devices(|devices| devices.touch(&device, now))
    {
        log::warn!("remote: could not record {device}'s visit: {error}");
    }
    env.shared.publish();
    log::info!("remote: device {name} ({device}) connected");

    let (daemon_end, pump_end) = tokio::io::duplex(STREAM_BYTES);
    let connection = tokio::spawn((env.acceptor)(
        daemon_end,
        PeerInfo {
            device_id: device.clone(),
            device_name: name.clone(),
        },
    ));
    let (frames_tx, mut frames_rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_FRAMES);
    let relay_out = env.out.clone();
    let forward = tokio::spawn(async move {
        while let Some(frame) = frames_rx.recv().await {
            if relay_out.send(data(slot, frame)).await.is_err() {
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

async fn send(env: &SlotEnv, slot: u8, frame: Vec<u8>) -> bool {
    env.out.send(data(slot, frame)).await.is_ok()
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

async fn refuse(env: &SlotEnv, slot: u8, reason: &str) -> Handshake {
    log::info!("remote: refused a session on slot {slot}: {reason}");
    let _ = send(env, slot, reply(REPLY_REFUSED, reason.as_bytes())).await;
    Handshake::Over
}

async fn handshake(
    env: &SlotEnv,
    slot: u8,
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

async fn resume(
    env: &SlotEnv,
    slot: u8,
    room: &[u8; 16],
    msg1: &[u8],
    inbound: &mut mpsc::Receiver<Vec<u8>>,
    cancel: &CancellationToken,
) -> Handshake {
    let known = env.shared.with_devices(|devices| devices.public_keys());
    let resumed = match host_resume(&env.host, room, &known, msg1) {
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
    if !send(env, slot, reply(REPLY_OK, &resumed.reply)).await {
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
    slot: u8,
    room: &[u8; 16],
    msg1: &[u8],
    inbound: &mut mpsc::Receiver<Vec<u8>>,
    cancel: &CancellationToken,
) -> Handshake {
    let open = env
        .shared
        .with_pairing(|book| book.secret(unix_now()).is_some());
    if !open {
        return refuse(env, slot, "no pairing is open").await;
    }
    let (responder, msg2) = match host_begin_pair(&env.host, room, msg1) {
        Ok(started) => started,
        Err(error) => {
            log::info!("remote: pairing hello failed: {error}");
            return refuse(env, slot, "handshake failed").await;
        }
    };
    if !send(env, slot, reply(REPLY_OK, &msg2)).await {
        return Handshake::Over;
    }
    let Some(msg3) = next_frame(inbound, cancel).await else {
        return Handshake::Over;
    };
    // The secret is read again: the offer may have been spent, withdrawn or expired
    // while this device took its time.
    let Some(secret) = env.shared.with_pairing(|book| book.secret(unix_now())) else {
        log::info!("remote: the pairing offer closed during a handshake");
        return Handshake::Over;
    };
    let (mut transport, hello) = match responder.finish(&msg3, &secret) {
        Ok(done) => done,
        Err(error) => {
            log::info!("remote: pairing handshake failed (wrong secret?): {error}");
            env.shared.with_pairing(|book| book.failed());
            env.shared.publish();
            return Handshake::Over;
        }
    };
    let now = unix_now();
    let record = match env
        .shared
        .with_devices(|devices| devices.upsert(&hello.name, &hello.public, now))
    {
        Ok(record) => record,
        Err(error) => {
            // The offer stays open: the user can make room and the device can retry.
            let reason = match &error {
                RemoteError::PairingRefused(reason) => reason.clone(),
                other => other.to_string(),
            };
            log::warn!("remote: could not store a new device: {error}");
            if let Ok(frame) = transport.seal_control(Kind::Close, &reason) {
                let _ = send(env, slot, frame).await;
            }
            return Handshake::Over;
        }
    };
    env.shared.with_pairing(|book| book.consume());
    env.shared.set_expiry_task(None);
    env.shared.publish();
    let paired = match transport.seal_control(Kind::Paired, "") {
        Ok(frame) => frame,
        Err(_) => return Handshake::Over,
    };
    if !send(env, slot, paired).await {
        return Handshake::Over;
    }
    log::info!("remote: paired device {} ({})", record.name, record.id());
    Handshake::Done(Box::new(Established {
        transport,
        device: record.id(),
        name: record.name,
    }))
}
