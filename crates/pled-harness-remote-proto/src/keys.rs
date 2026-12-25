//! Keys, ids and the encodings the pairing code and the stores share.
//!
//! One static X25519 keypair per side. The private half is a [`Zeroizing`] array
//! and has no `Debug`; the public half is what every id and the room derive from.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use blake2::{Blake2s256, Digest};
use snow::params::{DHChoice, NoiseParams};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use zeroize::{Zeroize, Zeroizing};

use crate::error::ProtoError;

pub const KEY_LEN: usize = 32;
/// Bytes of the room id (hex-encoded to twice as many characters).
pub const ROOM_ID_BYTES: usize = 16;
/// Bytes of a device id (hex-encoded to twice as many characters).
const DEVICE_ID_BYTES: usize = 8;
/// Domain separator for the relay host-ownership authentication token.
const HOST_AUTH_TAG: &[u8] = b"pled-relay-host-auth/1";
/// HTTP header carrying the host's room-ownership token on WebSocket upgrade.
pub const HOST_TOKEN_HEADER: &str = "x-pled-host-token";

pub type PublicKey = [u8; KEY_LEN];
pub type Secret = Zeroizing<[u8; KEY_LEN]>;

/// A static X25519 keypair.
#[derive(Clone)]
pub struct KeyPair {
    private: Secret,
    public: PublicKey,
}

impl KeyPair {
    pub fn generate() -> Result<Self, ProtoError> {
        let params: NoiseParams = crate::noise::RESUME_PATTERN.parse()?;
        let mut pair = snow::Builder::new(params).generate_keypair()?;
        let mut private = Zeroizing::new([0u8; KEY_LEN]);
        if pair.private.len() != KEY_LEN {
            pair.private.zeroize();
            return Err(ProtoError::Invalid("a key is not 32 bytes".into()));
        }
        private.copy_from_slice(&pair.private);
        pair.private.zeroize();
        let public = to_key(&pair.public)?;
        Ok(Self { private, public })
    }

    /// The pair whose private half is `private` (the public half is derived).
    pub fn from_private(private: Secret) -> Result<Self, ProtoError> {
        let mut dh = DefaultResolver
            .resolve_dh(&DHChoice::Curve25519)
            .ok_or_else(|| ProtoError::Invalid("no X25519 implementation".into()))?;
        dh.set(&*private);
        let public = to_key(dh.pubkey())?;
        Ok(Self { private, public })
    }

    pub fn public(&self) -> &PublicKey {
        &self.public
    }

    pub fn private(&self) -> &[u8; KEY_LEN] {
        &self.private
    }

    /// The private half, for the owner's key file.
    pub fn export_private(&self) -> Secret {
        self.private.clone()
    }
}

fn to_key(bytes: &[u8]) -> Result<[u8; KEY_LEN], ProtoError> {
    bytes
        .try_into()
        .map_err(|_| ProtoError::Invalid("a key is not 32 bytes".into()))
}

/// `N` bytes from the operating system's (or platform's) generator.
pub fn random_bytes<const N: usize>() -> Result<Zeroizing<[u8; N]>, ProtoError> {
    let mut rng = DefaultResolver
        .resolve_rng()
        .ok_or_else(|| ProtoError::Invalid("no random generator".into()))?;
    let mut out = Zeroizing::new([0u8; N]);
    rng.try_fill_bytes(&mut *out)?;
    Ok(out)
}

fn blake2s(data: &[u8]) -> [u8; 32] {
    Blake2s256::digest(data).into()
}

/// Computes BLAKE2s-256 over a sequence of byte slices without intermediate allocation.
pub fn blake2s_chunks(chunks: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Blake2s256::new();
    for chunk in chunks {
        hasher.update(chunk);
    }
    hasher.finalize().into()
}

/// Derives the relay host authentication token from the host's static private key.
/// Returned zeroized on drop and must never be logged.
pub fn host_auth_token(private_key: &[u8; KEY_LEN]) -> Zeroizing<String> {
    let digest = Zeroizing::new(blake2s_chunks(&[HOST_AUTH_TAG, private_key]));
    Zeroizing::new(hex(&*digest))
}

/// The relay room of a host: BLAKE2s of its static public key, truncated. It reveals
/// nothing beyond what the key's owner already published to the device.
pub fn room_id(host: &PublicKey) -> [u8; ROOM_ID_BYTES] {
    let hash = blake2s(host);
    let mut room = [0u8; ROOM_ID_BYTES];
    room.copy_from_slice(&hash[..ROOM_ID_BYTES]);
    room
}

pub fn room_id_hex(host: &PublicKey) -> String {
    hex(&room_id(host))
}

/// A device's id: BLAKE2s of its public key, truncated.
pub fn device_id(device: &PublicKey) -> String {
    hex(&blake2s(device)[..DEVICE_ID_BYTES])
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Decodes a fixed-length lowercase or uppercase hex string into a zeroizing byte array.
pub fn from_hex_array<const N: usize>(text: &str) -> Result<Zeroizing<[u8; N]>, ProtoError> {
    let text = text.trim();
    if text.len() != N * 2 {
        return Err(ProtoError::Invalid(format!("expected {} hex chars", N * 2)));
    }
    let mut out = Zeroizing::new([0u8; N]);
    for (idx, chunk) in text.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(chunk[0])?;
        let lo = hex_nibble(chunk[1])?;
        out[idx] = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Result<u8, ProtoError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(ProtoError::Invalid("invalid hex character".into())),
    }
}

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn from_b64(text: &str) -> Result<Vec<u8>, ProtoError> {
    URL_SAFE_NO_PAD
        .decode(text.trim())
        .map_err(|_| ProtoError::Invalid("not base64url".into()))
}

pub fn key_from_b64(text: &str) -> Result<PublicKey, ProtoError> {
    to_key(&from_b64(text)?)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod keys_tests;
