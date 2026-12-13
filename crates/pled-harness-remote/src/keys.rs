//! Keys, ids and the encodings the pairing code and the stores share.
//!
//! One static X25519 keypair per side. The private half is a [`Zeroizing`] array
//! and has no `Debug`; the public half is what every id and the room derive from.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use blake2::{Blake2s256, Digest};
use snow::params::{DHChoice, NoiseParams};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use zeroize::Zeroizing;

use crate::error::RemoteError;

pub const KEY_LEN: usize = 32;
/// Bytes of the room id (hex-encoded to twice as many characters).
pub const ROOM_ID_BYTES: usize = 16;
/// Bytes of a device id (hex-encoded to twice as many characters).
const DEVICE_ID_BYTES: usize = 8;

pub type PublicKey = [u8; KEY_LEN];
pub type Secret = Zeroizing<[u8; KEY_LEN]>;

/// A static X25519 keypair.
#[derive(Clone)]
pub struct KeyPair {
    private: Secret,
    public: PublicKey,
}

impl KeyPair {
    pub fn generate() -> Result<Self, RemoteError> {
        let params: NoiseParams = crate::noise::RESUME_PATTERN.parse()?;
        let pair = snow::Builder::new(params).generate_keypair()?;
        let private = to_key(&pair.private)?;
        let public = to_key(&pair.public)?;
        Ok(Self {
            private: Zeroizing::new(private),
            public,
        })
    }

    /// The pair whose private half is `private` (the public half is derived).
    pub fn from_private(private: [u8; KEY_LEN]) -> Result<Self, RemoteError> {
        let mut dh = DefaultResolver
            .resolve_dh(&DHChoice::Curve25519)
            .ok_or_else(|| RemoteError::Invalid("no X25519 implementation".into()))?;
        dh.set(&private);
        let public = to_key(dh.pubkey())?;
        Ok(Self {
            private: Zeroizing::new(private),
            public,
        })
    }

    pub fn public(&self) -> &PublicKey {
        &self.public
    }

    pub(crate) fn private(&self) -> &[u8; KEY_LEN] {
        &self.private
    }

    /// The private half, for the owner's key file.
    pub fn export_private(&self) -> Secret {
        self.private.clone()
    }
}

fn to_key(bytes: &[u8]) -> Result<[u8; KEY_LEN], RemoteError> {
    bytes
        .try_into()
        .map_err(|_| RemoteError::Invalid("a key is not 32 bytes".into()))
}

/// `N` bytes from the operating system's generator.
pub fn random_bytes<const N: usize>() -> Result<Zeroizing<[u8; N]>, RemoteError> {
    let mut rng = DefaultResolver
        .resolve_rng()
        .ok_or_else(|| RemoteError::Invalid("no random generator".into()))?;
    let mut out = Zeroizing::new([0u8; N]);
    rng.try_fill_bytes(&mut *out)?;
    Ok(out)
}

fn blake2s(data: &[u8]) -> [u8; 32] {
    Blake2s256::digest(data).into()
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

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn from_b64(text: &str) -> Result<Vec<u8>, RemoteError> {
    URL_SAFE_NO_PAD
        .decode(text.trim())
        .map_err(|_| RemoteError::Invalid("not base64url".into()))
}

pub fn key_from_b64(text: &str) -> Result<PublicKey, RemoteError> {
    to_key(&from_b64(text)?)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod keys_tests;
