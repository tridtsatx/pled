//! Safe protocol operations exposed through the WASM C-ABI and host unit tests.

use pled_harness_remote_proto::keys::{
    KEY_LEN, KeyPair, ROOM_ID_BYTES, device_id, from_hex_array, hex, room_id, room_id_hex,
};
use pled_harness_remote_proto::noise::{
    Kind, Mode, PairingInitiator, REPLY_OK, REPLY_REFUSED, Received, ResumeInitiator, Transport,
    device_begin_pair, device_begin_resume,
};
use pled_harness_remote_proto::pairing::PairingCode;
use pled_harness_remote_proto::{validate_relay_url, validate_remote_url};
use serde::Serialize;
use zeroize::Zeroizing;

/// How far past its expiry a pairing code is still tried (the host has the last word).
const CLOCK_SKEW_SECS: i64 = 5 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedPairingCode {
    pub host_key_hex: String,
    pub psk_hex: String,
    pub expires_at: i64,
    pub relay_url: String,
    pub room_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedKeypair {
    pub private_key_hex: String,
    pub public_key_hex: String,
    pub device_id: String,
}

/// Active device-side Noise `XXpsk3` pairing handshake.
pub struct PairSession {
    initiator: PairingInitiator,
    msg1: Vec<u8>,
}

/// Active device-side Noise `KK` resume handshake.
pub struct ResumeSession {
    initiator: ResumeInitiator,
    msg1: Vec<u8>,
}

/// Active Noise transport session with manual millisecond rekey clock.
pub struct WasmTransport {
    transport: Transport,
}

pub fn check_relay_url(url: &str) -> Result<(), String> {
    validate_relay_url(url)
}

pub fn check_remote_url(url: &str) -> Result<(), String> {
    validate_remote_url(url)
}

pub fn parse_pairing_code(code: &str) -> Result<ParsedPairingCode, String> {
    let parsed = PairingCode::parse(code).map_err(|err| err.to_string())?;
    let room_id = parsed.room_id();
    Ok(ParsedPairingCode {
        host_key_hex: hex(&parsed.host_key),
        psk_hex: hex(&*parsed.secret),
        expires_at: parsed.expires_at,
        relay_url: parsed.relay_url,
        room_id,
    })
}

pub fn generate_device_keypair() -> Result<GeneratedKeypair, String> {
    let pair = KeyPair::generate().map_err(|err| err.to_string())?;
    let private_key_hex = hex(&*pair.export_private());
    let public_key_hex = hex(pair.public());
    let id = device_id(pair.public());
    Ok(GeneratedKeypair {
        private_key_hex,
        public_key_hex,
        device_id: id,
    })
}

fn load_keypair(priv_hex: &str) -> Result<KeyPair, String> {
    let secret = from_hex_array::<KEY_LEN>(priv_hex).map_err(|err| err.to_string())?;
    KeyPair::from_private(secret).map_err(|err| err.to_string())
}

fn unwrap_host_reply(reply: &[u8]) -> Result<&[u8], String> {
    match reply.split_first() {
        Some((&REPLY_OK, body)) => Ok(body),
        Some((&REPLY_REFUSED, reason)) => {
            Err(format!("refused: {}", String::from_utf8_lossy(reason)))
        }
        _ => Err("protocol violation: unexpected host reply".to_string()),
    }
}

fn prepend_mode(mode: Mode, msg1: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + msg1.len());
    out.push(mode as u8);
    out.extend_from_slice(msg1);
    out
}

impl PairSession {
    pub fn new(
        device_priv_hex: &str,
        device_name: &str,
        pairing_code: &str,
        now_unix_secs: i64,
    ) -> Result<Self, String> {
        let device = load_keypair(device_priv_hex)?;
        let code = PairingCode::parse(pairing_code).map_err(|err| err.to_string())?;
        if code.expired(now_unix_secs.saturating_sub(CLOCK_SKEW_SECS)) {
            return Err("pairing code has expired".to_string());
        }
        let (initiator, msg1) =
            device_begin_pair(&device, &code.host_key, &code.secret, device_name)
                .map_err(|err| err.to_string())?;
        Ok(Self {
            initiator,
            msg1: prepend_mode(Mode::Pair, &msg1),
        })
    }

    pub fn first_message(&self) -> &[u8] {
        &self.msg1
    }

    /// Verifies the host reply and pinned static key BEFORE returning `msg3` and the transport.
    pub fn handle_host_reply(
        self,
        reply: &[u8],
        now_ms: u64,
    ) -> Result<(Vec<u8>, WasmTransport), String> {
        let msg2 = unwrap_host_reply(reply)?;
        let (msg3, mut transport) = self.initiator.finish(msg2).map_err(|err| err.to_string())?;
        transport.set_clock_ms(now_ms);
        Ok((msg3, WasmTransport { transport }))
    }
}

impl ResumeSession {
    pub fn new(device_priv_hex: &str, host_pub_hex: &str, room_hex: &str) -> Result<Self, String> {
        let device = load_keypair(device_priv_hex)?;
        let host_pub: [u8; KEY_LEN] =
            *from_hex_array::<KEY_LEN>(host_pub_hex).map_err(|err| err.to_string())?;
        let provided_room: Zeroizing<[u8; ROOM_ID_BYTES]> =
            from_hex_array::<ROOM_ID_BYTES>(room_hex).map_err(|err| err.to_string())?;
        let expected_room = room_id(&host_pub);
        if *provided_room != expected_room {
            return Err(format!(
                "room id does not match host key (expected {})",
                room_id_hex(&host_pub)
            ));
        }
        let (initiator, msg1) =
            device_begin_resume(&device, &host_pub).map_err(|err| err.to_string())?;
        Ok(Self {
            initiator,
            msg1: prepend_mode(Mode::Resume, &msg1),
        })
    }

    pub fn first_message(&self) -> &[u8] {
        &self.msg1
    }

    /// Finishes the resume handshake and emits the encrypted `Ready` liveness proof frame.
    pub fn handle_host_reply(
        self,
        reply: &[u8],
        now_ms: u64,
    ) -> Result<(Vec<u8>, WasmTransport), String> {
        let msg2 = unwrap_host_reply(reply)?;
        let mut transport = self.initiator.finish(msg2).map_err(|err| err.to_string())?;
        transport.set_clock_ms(now_ms);
        let ready = transport
            .seal_control(Kind::Ready, "")
            .map_err(|err| err.to_string())?;
        Ok((ready, WasmTransport { transport }))
    }
}

impl WasmTransport {
    pub fn encrypt_stream_packed(&mut self, bytes: &[u8], now_ms: u64) -> Result<Vec<u8>, String> {
        let frames = self
            .transport
            .seal_stream_at(bytes, now_ms)
            .map_err(|err| err.to_string())?;
        pack_frames(&frames)
    }

    /// Decrypts a single transport frame and returns `[kind_byte][payload...]`.
    pub fn decrypt_frame_tagged(&mut self, frame: &[u8]) -> Result<Vec<u8>, String> {
        let received = self.transport.open(frame).map_err(|err| err.to_string())?;
        let mut out = Vec::new();
        match received {
            Received::Data(payload) => {
                out.reserve(1 + payload.len());
                out.push(Kind::Data as u8);
                out.extend_from_slice(&payload);
            }
            Received::Rekeyed => out.push(Kind::Rekey as u8),
            Received::Close(reason) => {
                out.reserve(1 + reason.len());
                out.push(Kind::Close as u8);
                out.extend_from_slice(reason.as_bytes());
            }
            Received::Paired => out.push(Kind::Paired as u8),
            Received::Ready => out.push(Kind::Ready as u8),
        }
        Ok(out)
    }

    pub fn maybe_rekey(&mut self, now_ms: u64) -> Result<Option<Vec<u8>>, String> {
        self.transport
            .maybe_rekey_at(now_ms)
            .map_err(|err| err.to_string())
    }

    #[cfg(test)]
    pub(crate) fn set_rekey_policy(
        &mut self,
        policy: pled_harness_remote_proto::noise::RekeyPolicy,
    ) {
        self.transport.set_rekey_policy(policy);
    }
}

pub fn pack_frames(frames: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let total = frames
        .iter()
        .try_fold(0usize, |acc, frame| acc.checked_add(4 + frame.len()))
        .ok_or_else(|| "frame buffer overflow".to_string())?;
    let mut out = Vec::with_capacity(total);
    for frame in frames {
        let len = u32::try_from(frame.len()).map_err(|_| "frame too large".to_string())?;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(frame);
    }
    Ok(out)
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod ops_tests;
