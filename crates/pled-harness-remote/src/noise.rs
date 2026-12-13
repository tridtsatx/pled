//! Noise sessions between the host (the daemon) and a device.
//!
//! - First pairing: `Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s` with the one-time pairing
//!   secret as the PSK. The device pins the host's static key from the pairing code and
//!   sends its name in the third message; the host learns the device's static key.
//! - Paired devices: `Noise_KK_25519_ChaChaPoly_BLAKE2s`, both statics known.
//!
//! Both bind `pled-remote/1 || room || mode` as the prologue. After the handshake
//! the [`Transport`] carries the daemon's byte stream in Noise messages of at most 65535
//! bytes (the protocol's limit), each holding one kind byte and up to 65518 bytes of
//! stream; it rekeys the sending direction every [`RekeyPolicy::messages`] messages or
//! [`RekeyPolicy::age`], announced in-band so the receiver rekeys in step.

use std::time::{Duration, Instant};

use snow::params::NoiseParams;
use snow::{HandshakeState, TransportState};
use zeroize::Zeroizing;

use crate::error::RemoteError;
use crate::keys::{KEY_LEN, KeyPair, PublicKey, ROOM_ID_BYTES, Secret};

pub const PAIR_PATTERN: &str = "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s";
pub const RESUME_PATTERN: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2s";
/// The Noise protocol's limit for one message, handshake or transport.
pub const MAX_NOISE_MESSAGE: usize = 65535;
const TAG_LEN: usize = 16;
/// Stream bytes one transport message carries (the kind byte takes one).
pub const MAX_STREAM_CHUNK: usize = MAX_NOISE_MESSAGE - TAG_LEN - 1;
/// The device name travels in the third pairing message.
const MAX_NAME_BYTES: usize = 4 * pled_harness_types::REMOTE_DEVICE_NAME_MAX_CHARS;
const PSK_LOCATION: u8 = 3;
const PROLOGUE_TAG: &[u8] = b"pled-remote/1";

/// First byte of the host's answer to a device's first message: the handshake goes on
/// (the rest is the Noise reply) ...
pub const REPLY_OK: u8 = 0x10;
/// ... or the host will not talk to this device (the rest is the reason).
pub const REPLY_REFUSED: u8 = 0x11;

/// Which handshake a session opens with (the first byte a device sends).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Pair = 1,
    Resume = 2,
}

impl Mode {
    pub fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Pair),
            2 => Some(Self::Resume),
            _ => None,
        }
    }
}

fn prologue(room: &[u8; ROOM_ID_BYTES], mode: Mode) -> Vec<u8> {
    let mut out = Vec::with_capacity(PROLOGUE_TAG.len() + ROOM_ID_BYTES + 1);
    out.extend_from_slice(PROLOGUE_TAG);
    out.extend_from_slice(room);
    out.push(mode as u8);
    out
}

fn params(pattern: &str) -> Result<NoiseParams, RemoteError> {
    Ok(pattern.parse()?)
}

fn read(hs: &mut HandshakeState, message: &[u8]) -> Result<Vec<u8>, RemoteError> {
    if message.len() > MAX_NOISE_MESSAGE {
        return Err(RemoteError::Protocol("handshake message too long"));
    }
    let mut payload = vec![0u8; MAX_NOISE_MESSAGE];
    let len = hs.read_message(message, &mut payload)?;
    payload.truncate(len);
    Ok(payload)
}

fn write(hs: &mut HandshakeState, payload: &[u8]) -> Result<Vec<u8>, RemoteError> {
    let mut out = vec![0u8; MAX_NOISE_MESSAGE];
    let len = hs.write_message(payload, &mut out)?;
    out.truncate(len);
    Ok(out)
}

fn peer_key(hs: &HandshakeState) -> Result<PublicKey, RemoteError> {
    hs.get_remote_static()
        .and_then(|key| <[u8; KEY_LEN]>::try_from(key).ok())
        .ok_or(RemoteError::Protocol(
            "the handshake revealed no static key",
        ))
}

/// What the host learns of a device that just paired.
#[derive(Debug, PartialEq, Eq)]
pub struct PeerHello {
    pub public: PublicKey,
    pub name: String,
}

// ----- host side ------------------------------------------------------------------

/// The host's half of a pairing handshake after it answered the first message.
pub struct PairingResponder {
    hs: HandshakeState,
}

/// Reads the device's first pairing message; returns the state and the reply to send.
pub fn host_begin_pair(
    host: &KeyPair,
    room: &[u8; ROOM_ID_BYTES],
    msg1: &[u8],
) -> Result<(PairingResponder, Vec<u8>), RemoteError> {
    let mut hs = snow::Builder::new(params(PAIR_PATTERN)?)
        .local_private_key(host.private())?
        .prologue(&prologue(room, Mode::Pair))?
        .build_responder()?;
    read(&mut hs, msg1)?;
    let reply = write(&mut hs, &[])?;
    Ok((PairingResponder { hs }, reply))
}

impl PairingResponder {
    /// Reads the third message with `secret` as the PSK: a wrong secret fails here.
    pub fn finish(
        mut self,
        msg3: &[u8],
        secret: &Secret,
    ) -> Result<(Transport, PeerHello), RemoteError> {
        self.hs.set_psk(usize::from(PSK_LOCATION), &**secret)?;
        let payload = read(&mut self.hs, msg3)?;
        if payload.len() > MAX_NAME_BYTES {
            return Err(RemoteError::Protocol("device name too long"));
        }
        let name = String::from_utf8_lossy(&payload).into_owned();
        let public = peer_key(&self.hs)?;
        let transport = Transport::new(self.hs.into_transport_mode()?);
        Ok((transport, PeerHello { public, name }))
    }
}

/// A resumed session: which of the offered keys opened it, the reply, the transport.
pub struct Resumed {
    pub index: usize,
    pub reply: Vec<u8>,
    pub transport: Transport,
}

/// Tries each paired device's key against the first message (the host does not know
/// which device dials); `None` when none of them opens it.
pub fn host_resume(
    host: &KeyPair,
    room: &[u8; ROOM_ID_BYTES],
    known: &[PublicKey],
    msg1: &[u8],
) -> Result<Option<Resumed>, RemoteError> {
    let prologue = prologue(room, Mode::Resume);
    for (index, device) in known.iter().enumerate() {
        let mut hs = snow::Builder::new(params(RESUME_PATTERN)?)
            .local_private_key(host.private())?
            .remote_public_key(device)?
            .prologue(&prologue)?
            .build_responder()?;
        if read(&mut hs, msg1).is_err() {
            continue;
        }
        let reply = write(&mut hs, &[])?;
        let transport = Transport::new(hs.into_transport_mode()?);
        return Ok(Some(Resumed {
            index,
            reply,
            transport,
        }));
    }
    Ok(None)
}

// ----- device side ----------------------------------------------------------------

pub struct PairingInitiator {
    hs: HandshakeState,
    host: PublicKey,
    name: String,
}

/// The device's first pairing message (without the mode byte) and the state to finish with.
pub fn device_begin_pair(
    device: &KeyPair,
    host: &PublicKey,
    secret: &Secret,
    name: &str,
) -> Result<(PairingInitiator, Vec<u8>), RemoteError> {
    let room = crate::keys::room_id(host);
    let mut hs = snow::Builder::new(params(PAIR_PATTERN)?)
        .local_private_key(device.private())?
        .psk(PSK_LOCATION, secret)?
        .prologue(&prologue(&room, Mode::Pair))?
        .build_initiator()?;
    let msg1 = write(&mut hs, &[])?;
    Ok((
        PairingInitiator {
            hs,
            host: *host,
            name: name.to_string(),
        },
        msg1,
    ))
}

impl PairingInitiator {
    /// Reads the host's reply, checks it is the host the pairing code named, and writes
    /// the third message (the device's name rides in it).
    pub fn finish(mut self, msg2: &[u8]) -> Result<(Vec<u8>, Transport), RemoteError> {
        read(&mut self.hs, msg2)?;
        if peer_key(&self.hs)? != self.host {
            return Err(RemoteError::Protocol(
                "the host is not the one the pairing code names",
            ));
        }
        let msg3 = write(&mut self.hs, self.name.as_bytes())?;
        Ok((msg3, Transport::new(self.hs.into_transport_mode()?)))
    }
}

pub struct ResumeInitiator {
    hs: HandshakeState,
}

/// The device's first resume message (without the mode byte).
pub fn device_begin_resume(
    device: &KeyPair,
    host: &PublicKey,
) -> Result<(ResumeInitiator, Vec<u8>), RemoteError> {
    let room = crate::keys::room_id(host);
    let mut hs = snow::Builder::new(params(RESUME_PATTERN)?)
        .local_private_key(device.private())?
        .remote_public_key(host)?
        .prologue(&prologue(&room, Mode::Resume))?
        .build_initiator()?;
    let msg1 = write(&mut hs, &[])?;
    Ok((ResumeInitiator { hs }, msg1))
}

impl ResumeInitiator {
    pub fn finish(mut self, msg2: &[u8]) -> Result<Transport, RemoteError> {
        read(&mut self.hs, msg2)?;
        Ok(Transport::new(self.hs.into_transport_mode()?))
    }
}

// ----- transport ------------------------------------------------------------------

/// What a transport message is, the first byte of its plaintext.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// Bytes of the daemon's stream.
    Data = 0,
    /// The sender rekeyed its sending direction after this message.
    Rekey = 1,
    /// The sender ends the session; the body says why.
    Close = 2,
    /// The host stored the device: pairing is done.
    Paired = 3,
    /// The device is live: its first message after a resume handshake. The `KK` hello
    /// can be replayed by whoever carried it, so the host starts nothing until the
    /// device proves, with a message of this session's key, that it is really there.
    Ready = 4,
}

impl Kind {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::Data),
            1 => Some(Self::Rekey),
            2 => Some(Self::Close),
            3 => Some(Self::Paired),
            4 => Some(Self::Ready),
            _ => None,
        }
    }
}

/// A message after decryption.
#[derive(Debug, PartialEq, Eq)]
pub enum Received {
    Data(Vec<u8>),
    Close(String),
    Paired,
    Ready,
    /// The sender rekeyed; this side followed.
    Rekeyed,
}

/// When the sending direction rekeys: after this many messages or this long since the
/// last rekey, whichever comes first, checked when the next message is sent (no timer).
#[derive(Clone, Copy, Debug)]
pub struct RekeyPolicy {
    pub messages: u64,
    pub age: Duration,
}

impl Default for RekeyPolicy {
    fn default() -> Self {
        Self {
            messages: 1024,
            age: Duration::from_secs(10 * 60),
        }
    }
}

/// An established session's two ciphers.
pub struct Transport {
    state: TransportState,
    policy: RekeyPolicy,
    sent_since_rekey: u64,
    rekeyed_at: Instant,
}

impl Transport {
    fn new(state: TransportState) -> Self {
        Self {
            state,
            policy: RekeyPolicy::default(),
            sent_since_rekey: 0,
            rekeyed_at: Instant::now(),
        }
    }

    pub fn set_rekey_policy(&mut self, policy: RekeyPolicy) {
        self.policy = policy;
    }

    /// Messages sent under the current sending key.
    pub fn sent_since_rekey(&self) -> u64 {
        self.sent_since_rekey
    }

    fn seal_one(&mut self, kind: Kind, body: &[u8]) -> Result<Vec<u8>, RemoteError> {
        if body.len() > MAX_STREAM_CHUNK {
            return Err(RemoteError::Protocol("message body over the Noise limit"));
        }
        let mut plain = Zeroizing::new(Vec::with_capacity(body.len() + 1));
        plain.push(kind as u8);
        plain.extend_from_slice(body);
        let mut out = vec![0u8; plain.len() + TAG_LEN];
        let len = self.state.write_message(&plain, &mut out)?;
        out.truncate(len);
        self.sent_since_rekey += 1;
        Ok(out)
    }

    /// Splits `data` into transport messages (each within the Noise limit), announcing
    /// and applying a rekey first when one is due.
    pub fn seal_stream(&mut self, data: &[u8]) -> Result<Vec<Vec<u8>>, RemoteError> {
        let mut frames = Vec::with_capacity(data.len() / MAX_STREAM_CHUNK + 1);
        for chunk in crate::chunk::chunks(data) {
            if self.rekey_due() {
                frames.push(self.seal_one(Kind::Rekey, &[])?);
                self.state.rekey_outgoing();
                self.sent_since_rekey = 0;
                self.rekeyed_at = Instant::now();
            }
            frames.push(self.seal_one(Kind::Data, chunk)?);
        }
        Ok(frames)
    }

    /// A control message (`Close`, `Paired`, `Ready`).
    pub fn seal_control(&mut self, kind: Kind, body: &str) -> Result<Vec<u8>, RemoteError> {
        let body = crate::chunk::truncate_utf8(body, 200);
        self.seal_one(kind, body.as_bytes())
    }

    fn rekey_due(&self) -> bool {
        self.sent_since_rekey >= self.policy.messages
            || (self.sent_since_rekey > 0 && self.rekeyed_at.elapsed() >= self.policy.age)
    }

    /// Decrypts one transport message. Any failure (a forged, dropped, replayed or
    /// reordered message) means the session is over: Noise nonces only move forward.
    pub fn open(&mut self, frame: &[u8]) -> Result<Received, RemoteError> {
        if frame.len() > MAX_NOISE_MESSAGE {
            return Err(RemoteError::Protocol("transport message too long"));
        }
        let mut plain = Zeroizing::new(vec![0u8; frame.len()]);
        let len = self.state.read_message(frame, &mut plain)?;
        let (kind, body) = plain[..len]
            .split_first()
            .ok_or(RemoteError::Protocol("empty transport message"))?;
        match Kind::from_byte(*kind).ok_or(RemoteError::Protocol("unknown message kind"))? {
            Kind::Data => Ok(Received::Data(body.to_vec())),
            Kind::Rekey => {
                self.state.rekey_incoming();
                Ok(Received::Rekeyed)
            }
            Kind::Close => Ok(Received::Close(String::from_utf8_lossy(body).into_owned())),
            Kind::Paired => Ok(Received::Paired),
            Kind::Ready => Ok(Received::Ready),
        }
    }
}

#[cfg(test)]
#[path = "noise_tests.rs"]
mod noise_tests;
