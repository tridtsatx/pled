//! The device side: pair with a host from a pairing code, then reconnect with the
//! stored identity. This is the reference for the Android client; `pled remote connect`
//! uses it.
//!
//! A [`DeviceLink`] hands out a plaintext duplex stream carrying the daemon's NDJSON
//! protocol, exactly as a local socket would.

use std::path::Path;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::devices::sanitize_name;
use crate::error::RemoteError;
use crate::files::{read_optional, write_private};
use crate::keys::{KEY_LEN, KeyPair, PublicKey, b64, key_from_b64};
use crate::noise::{
    Kind, Mode, REPLY_OK, REPLY_REFUSED, Received, Transport, device_begin_pair,
    device_begin_resume,
};
use crate::pairing::PairingCode;
use crate::pump::{self, End};
use crate::relay_client::{self, Socket};
use crate::relay_wire::{Role, endpoint};

/// How long each step of a handshake may take.
const STEP: Duration = Duration::from_secs(15);
const STREAM_BYTES: usize = 256 * 1024;
const FRAME_QUEUE: usize = 32;
/// How far past its expiry a code is still tried: the host has the last word.
const CLOCK_SKEW_SECS: i64 = 5 * 60;
const PROTECTED_HEADER: &[u8] = b"PLED-DEVICE\0\x01";

/// Platform-owned authenticated encryption of a complete serialized identity.
/// Implementations must keep their key across restarts and reject damaged ciphertext.
pub trait IdentityCipher: Sync {
    fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>, String>;
    fn open(&self, bytes: &[u8]) -> Result<Vec<u8>, String>;
}

/// What a paired device keeps: its own key and where its host is.
pub struct DeviceIdentity {
    pub name: String,
    pub relay_url: String,
    pub host_key: PublicKey,
    keypair: KeyPair,
}

#[derive(Serialize, Deserialize)]
struct IdentityFile {
    name: String,
    relay_url: String,
    host_key: String,
    private_key: String,
}

impl DeviceIdentity {
    pub fn load(path: &Path) -> Result<Option<Self>, RemoteError> {
        let Some(bytes) = read_optional(path)? else {
            return Ok(None);
        };
        Self::from_bytes(path, &Zeroizing::new(bytes)).map(Some)
    }

    fn from_bytes(path: &Path, bytes: &[u8]) -> Result<Self, RemoteError> {
        let store = |reason: String| RemoteError::Store {
            path: path.to_path_buf(),
            reason,
        };
        let file: IdentityFile =
            serde_json::from_slice(bytes).map_err(|error| store(error.to_string()))?;
        let private = Zeroizing::new(
            crate::keys::from_b64(&file.private_key).map_err(|error| store(error.to_string()))?,
        );
        let private: [u8; KEY_LEN] = private
            .as_slice()
            .try_into()
            .map_err(|_| store("the private key is not 32 bytes".into()))?;
        Ok(Self {
            name: file.name,
            relay_url: file.relay_url,
            host_key: key_from_b64(&file.host_key).map_err(|error| store(error.to_string()))?,
            keypair: KeyPair::from_private(private)?,
        })
    }

    /// Loads encrypted storage, migrating a validated legacy JSON file atomically.
    /// Decryption failures never fall back to a plaintext identity.
    pub fn load_protected(
        path: &Path,
        cipher: &(impl IdentityCipher + ?Sized),
    ) -> Result<Option<Self>, RemoteError> {
        let Some(bytes) = read_optional(path)
            .map_err(|_| Self::protected_error(path, "could not read protected identity"))?
        else {
            return Ok(None);
        };
        let bytes = Zeroizing::new(bytes);
        let legacy = bytes.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{');
        let plain =
            if legacy {
                bytes
            } else {
                let sealed = bytes.strip_prefix(PROTECTED_HEADER).ok_or_else(|| {
                    Self::protected_error(path, "invalid protected identity format")
                })?;
                Zeroizing::new(cipher.open(sealed).map_err(|_| {
                    Self::protected_error(path, "could not open protected identity")
                })?)
            };
        let identity = Self::from_bytes(path, &plain)
            .map_err(|_| Self::protected_error(path, "invalid protected identity"))?;
        pled_harness_types::validate_relay_url(&identity.relay_url)
            .map_err(|_| Self::protected_error(path, "invalid protected identity"))?;
        if legacy {
            identity.save_protected(path, cipher)?;
        }
        Ok(Some(identity))
    }

    /// Seals and verifies entirely in memory before replacing the private file.
    pub fn save_protected(
        &self,
        path: &Path,
        cipher: &(impl IdentityCipher + ?Sized),
    ) -> Result<(), RemoteError> {
        pled_harness_types::validate_relay_url(&self.relay_url)
            .map_err(|_| Self::protected_error(path, "invalid protected identity"))?;
        let plain = self
            .serialized(path)
            .map_err(|_| Self::protected_error(path, "could not serialize protected identity"))?;
        let sealed = cipher
            .seal(&plain)
            .map_err(|_| Self::protected_error(path, "could not seal protected identity"))?;
        let verified = Zeroizing::new(
            cipher
                .open(&sealed)
                .map_err(|_| Self::protected_error(path, "could not verify protected identity"))?,
        );
        if *verified != *plain {
            return Err(Self::protected_error(
                path,
                "protected identity verification failed",
            ));
        }
        let mut bytes = Vec::with_capacity(PROTECTED_HEADER.len() + sealed.len());
        bytes.extend_from_slice(PROTECTED_HEADER);
        bytes.extend_from_slice(&sealed);
        write_private(path, &bytes)
            .map_err(|_| Self::protected_error(path, "could not write protected identity"))
    }

    fn protected_error(path: &Path, reason: &str) -> RemoteError {
        RemoteError::Store {
            path: path.to_path_buf(),
            reason: reason.into(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), RemoteError> {
        write_private(path, &self.serialized(path)?)
    }

    fn serialized(&self, path: &Path) -> Result<Zeroizing<Vec<u8>>, RemoteError> {
        let file = IdentityFile {
            name: self.name.clone(),
            relay_url: self.relay_url.clone(),
            host_key: b64(&self.host_key),
            private_key: b64(&*self.keypair.export_private()),
        };
        Ok(Zeroizing::new(serde_json::to_vec_pretty(&file).map_err(
            |error| RemoteError::Store {
                path: path.to_path_buf(),
                reason: error.to_string(),
            },
        )?))
    }

    pub fn public_key(&self) -> &PublicKey {
        self.keypair.public()
    }

    /// The device's static key pair (the hello of a resume is built from it).
    pub fn keypair(&self) -> &KeyPair {
        &self.keypair
    }
}

/// An open session with a host.
pub struct DeviceLink {
    /// The daemon's NDJSON protocol in plaintext; drop it to end the session.
    pub stream: DuplexStream,
    /// The session's lifetime; split it off with a destructure to keep using `stream`.
    pub handle: LinkHandle,
}

/// The running session behind a [`DeviceLink`]'s stream.
pub struct LinkHandle {
    pump: JoinHandle<End>,
    cancel: CancellationToken,
}

impl LinkHandle {
    /// Ends the session and returns why it ended.
    pub async fn close(self) -> End {
        self.cancel.cancel();
        self.pump.await.unwrap_or(End::Cancelled)
    }

    /// Waits until the session ends by itself (the host closed it, the link broke).
    pub async fn ended(&mut self) -> End {
        (&mut self.pump).await.unwrap_or(End::Cancelled)
    }
}

impl DeviceLink {
    /// Ends the session and returns why it ended.
    pub async fn close(self) -> End {
        drop(self.stream);
        self.handle.close().await
    }

    /// Waits until the session ends by itself.
    pub async fn ended(&mut self) -> End {
        self.handle.ended().await
    }
}

async fn recv_binary(socket: &mut Socket) -> Result<Vec<u8>, RemoteError> {
    loop {
        match tokio::time::timeout(STEP, socket.next()).await {
            Err(_) => return Err(RemoteError::Timeout("waiting for the host")),
            Ok(None) => {
                return Err(RemoteError::Closed(
                    "the relay closed the connection".into(),
                ));
            }
            Ok(Some(Err(error))) => return Err(RemoteError::Relay(error.to_string())),
            Ok(Some(Ok(Message::Binary(bytes)))) => return Ok(bytes.to_vec()),
            Ok(Some(Ok(Message::Close(frame)))) => {
                let reason = frame
                    .map(|frame| frame.reason.to_string())
                    .filter(|reason| !reason.is_empty())
                    .unwrap_or_else(|| "the relay closed the connection".into());
                return Err(RemoteError::Closed(reason));
            }
            Ok(Some(Ok(_))) => {}
        }
    }
}

async fn send_binary(socket: &mut Socket, bytes: Vec<u8>) -> Result<(), RemoteError> {
    socket
        .send(Message::Binary(bytes.into()))
        .await
        .map_err(|error| RemoteError::Relay(error.to_string()))
}

/// Strips the host's answer tag: the Noise reply, or the host's refusal.
fn handshake_reply(frame: Vec<u8>) -> Result<Vec<u8>, RemoteError> {
    match frame.split_first() {
        Some((&REPLY_OK, rest)) => Ok(rest.to_vec()),
        Some((&REPLY_REFUSED, reason)) => Err(RemoteError::Refused(
            String::from_utf8_lossy(reason).into_owned(),
        )),
        _ => Err(RemoteError::Protocol(
            "unexpected first answer from the host",
        )),
    }
}

async fn dial(relay_url: &str, host: &PublicKey) -> Result<Socket, RemoteError> {
    let tls = relay_client::tls_config();
    relay_client::connect(&endpoint(relay_url, host, Role::Device), &tls).await
}

/// Pairs with the host named by `code` as a device called `name`. The returned identity
/// is what to keep (and [`DeviceIdentity::save`]) for later [`connect`]s.
pub async fn pair(
    code: &PairingCode,
    name: &str,
    now: i64,
) -> Result<(DeviceIdentity, DeviceLink), RemoteError> {
    // The host decides; this only spares a round trip for a code that is plainly old.
    // A device clock that runs minutes off must not refuse a good code.
    if code.expired(now - CLOCK_SKEW_SECS) {
        return Err(RemoteError::PairingRefused(
            "the pairing code has expired".into(),
        ));
    }
    let name = sanitize_name(name);
    let keypair = KeyPair::generate()?;
    let (initiator, msg1) = device_begin_pair(&keypair, &code.host_key, &code.secret, &name)?;
    let mut socket = dial(&code.relay_url, &code.host_key).await?;

    let mut hello = vec![Mode::Pair as u8];
    hello.extend_from_slice(&msg1);
    send_binary(&mut socket, hello).await?;
    let msg2 = handshake_reply(recv_binary(&mut socket).await?)?;
    let (msg3, mut transport) = initiator.finish(&msg2)?;
    send_binary(&mut socket, msg3).await?;

    // The host confirms with a sealed message once it stored this device; if it did
    // not accept the secret it just closes.
    let confirmation = recv_binary(&mut socket)
        .await
        .map_err(|error| match error {
            RemoteError::Closed(_) => RemoteError::PairingRefused(
                "the host closed the connection: wrong or expired code".into(),
            ),
            other => other,
        })?;
    match transport.open(&confirmation)? {
        Received::Paired => {}
        Received::Close(reason) => return Err(RemoteError::PairingRefused(reason)),
        Received::Data(_) | Received::Ready | Received::Rekeyed => {
            return Err(RemoteError::Protocol("unexpected answer to pairing"));
        }
    }
    let identity = DeviceIdentity {
        name,
        relay_url: code.relay_url.clone(),
        host_key: code.host_key,
        keypair,
    };
    Ok((identity, start(socket, transport)))
}

/// Opens a session with the host `identity` was paired with.
pub async fn connect(identity: &DeviceIdentity) -> Result<DeviceLink, RemoteError> {
    let (initiator, msg1) = device_begin_resume(&identity.keypair, &identity.host_key)?;
    let mut socket = dial(&identity.relay_url, &identity.host_key).await?;
    let mut hello = vec![Mode::Resume as u8];
    hello.extend_from_slice(&msg1);
    send_binary(&mut socket, hello).await?;
    let msg2 = handshake_reply(recv_binary(&mut socket).await?)?;
    let mut transport = initiator.finish(&msg2)?;
    // Proves this is a live device and not a replayed hello; the host starts nothing
    // before it.
    let ready = transport.seal_control(Kind::Ready, "")?;
    send_binary(&mut socket, ready).await?;
    Ok(start(socket, transport))
}

fn start(socket: Socket, transport: Transport) -> DeviceLink {
    let (app_end, pump_end) = tokio::io::duplex(STREAM_BYTES);
    let (inbound_tx, inbound_rx) = mpsc::channel(FRAME_QUEUE);
    let (outbound_tx, outbound_rx) = mpsc::channel(FRAME_QUEUE);
    let cancel = CancellationToken::new();
    let pump = tokio::spawn(pump::run(
        transport,
        pump_end,
        inbound_rx,
        outbound_tx,
        cancel.clone(),
    ));
    tokio::spawn(io_loop(socket, inbound_tx, outbound_rx));
    DeviceLink {
        stream: app_end,
        handle: LinkHandle { pump, cancel },
    }
}

/// Carries frames between the socket and the pump until either side is done.
async fn io_loop(
    mut socket: Socket,
    inbound: mpsc::Sender<Vec<u8>>,
    mut outbound: mpsc::Receiver<Vec<u8>>,
) {
    loop {
        tokio::select! {
            message = socket.next() => match message {
                Some(Ok(Message::Binary(bytes))) => {
                    if inbound.send(bytes.to_vec()).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Text(_) | Message::Frame(_))) => {}
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
            },
            frame = outbound.recv() => match frame {
                Some(frame) => {
                    if socket.send(Message::Binary(frame.into())).await.is_err() {
                        break;
                    }
                }
                // The pump ended and every frame it queued (a Close notice included) is out.
                None => break,
            },
        }
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod device_tests;
