//! Pairing: the code a device scans or pastes, and the host's book of open offers.
//!
//! The secret is the Noise PSK of the first handshake. It lives only in memory
//! ([`PairingBook`]) and in the code shown to the user; it is single use, expires after
//! [`REMOTE_PAIRING_TTL_SECS`] and dies after [`MAX_FAILURES`] wrong guesses.

use zeroize::Zeroizing;

use crate::REMOTE_PAIRING_TTL_SECS;
use crate::error::ProtoError;
use crate::keys::{KEY_LEN, PublicKey, Secret, b64, from_b64, random_bytes, room_id_hex};

/// Wrong handshakes an open offer survives before it is withdrawn.
const MAX_FAILURES: u8 = 5;
/// Start of every pairing code; the digit is the format version.
pub const CODE_PREFIX: &str = "pled://pair/1/";

/// What a device needs to pair: where, with whom, and the one-time secret.
pub struct PairingCode {
    pub relay_url: String,
    pub host_key: PublicKey,
    pub secret: Secret,
    /// Unix seconds.
    pub expires_at: i64,
}

impl PairingCode {
    /// The room this code leads to.
    pub fn room_id(&self) -> String {
        room_id_hex(&self.host_key)
    }

    /// `pled://pair/1/<base64url>`: host key, secret, expiry, relay URL.
    pub fn encode(&self) -> String {
        let mut raw = Zeroizing::new(Vec::with_capacity(KEY_LEN * 2 + 8 + self.relay_url.len()));
        raw.extend_from_slice(&self.host_key);
        raw.extend_from_slice(&*self.secret);
        raw.extend_from_slice(&self.expires_at.to_be_bytes());
        raw.extend_from_slice(self.relay_url.as_bytes());
        format!("{CODE_PREFIX}{}", b64(&raw))
    }

    pub fn parse(text: &str) -> Result<Self, ProtoError> {
        let body = text
            .trim()
            .strip_prefix(CODE_PREFIX)
            .ok_or(ProtoError::PairingCode("not a Pled Harness pairing code"))?;
        let raw = Zeroizing::new(
            from_b64(body).map_err(|_| ProtoError::PairingCode("the code is damaged"))?,
        );
        let fixed = KEY_LEN * 2 + 8;
        if raw.len() <= fixed {
            return Err(ProtoError::PairingCode("the code is too short"));
        }
        let host_key: PublicKey = raw[..KEY_LEN]
            .try_into()
            .map_err(|_| ProtoError::PairingCode("the code is damaged"))?;
        let secret: [u8; KEY_LEN] = raw[KEY_LEN..KEY_LEN * 2]
            .try_into()
            .map_err(|_| ProtoError::PairingCode("the code is damaged"))?;
        let expires_at = i64::from_be_bytes(
            raw[KEY_LEN * 2..fixed]
                .try_into()
                .map_err(|_| ProtoError::PairingCode("the code is damaged"))?,
        );
        let relay_url = std::str::from_utf8(&raw[fixed..])
            .map_err(|_| ProtoError::PairingCode("the relay address is damaged"))?
            .to_string();
        crate::url::validate_remote_url(&relay_url)
            .map_err(|_| ProtoError::PairingCode("the remote address is not acceptable"))?;
        Ok(Self {
            relay_url,
            host_key,
            secret: Zeroizing::new(secret),
            expires_at,
        })
    }

    /// Whether the code is past its expiry at `now` (Unix seconds).
    pub fn expired(&self, now: i64) -> bool {
        now >= self.expires_at
    }
}

struct Offer {
    offer_id: u64,
    secret: Secret,
    expires_at: i64,
    failures: u8,
}

/// The host's open pairing offer: at most one at a time (a new one replaces the old).
#[derive(Default)]
pub struct PairingBook {
    offer: Option<Offer>,
    next_offer_id: u64,
}

impl PairingBook {
    /// Opens a fresh offer at `now` (replacing an open one) and returns its code.
    pub fn open(
        &mut self,
        now: i64,
        relay_url: &str,
        host_key: &PublicKey,
    ) -> Result<PairingCode, ProtoError> {
        let secret = random_bytes::<KEY_LEN>()?;
        let expires_at = now + REMOTE_PAIRING_TTL_SECS;
        self.next_offer_id = self.next_offer_id.wrapping_add(1).max(1);
        let offer_id = self.next_offer_id;
        self.offer = Some(Offer {
            offer_id,
            secret: secret.clone(),
            expires_at,
            failures: 0,
        });
        Ok(PairingCode {
            relay_url: relay_url.to_string(),
            host_key: *host_key,
            secret,
            expires_at,
        })
    }

    /// The open offer's id and secret to run a handshake with, while unexpired.
    pub fn offer(&mut self, now: i64) -> Option<(u64, Secret)> {
        self.drop_if_expired(now);
        self.offer
            .as_ref()
            .map(|offer| (offer.offer_id, offer.secret.clone()))
    }

    /// The secret to run a handshake with, while the offer is open and unexpired.
    pub fn secret(&mut self, now: i64) -> Option<Secret> {
        self.offer(now).map(|(_, secret)| secret)
    }

    /// Whether `offer_id` is still the active, unexpired offer.
    pub fn has_matching(&mut self, offer_id: u64, now: i64) -> bool {
        self.drop_if_expired(now);
        self.offer
            .as_ref()
            .is_some_and(|offer| offer.offer_id == offer_id)
    }

    /// A handshake with the offer's PSK failed: after too many the offer is withdrawn.
    pub fn failed(&mut self) {
        if let Some(offer) = &mut self.offer {
            offer.failures += 1;
            if offer.failures >= MAX_FAILURES {
                self.offer = None;
            }
        }
    }

    /// Like [`failed`](Self::failed), but only affects `offer_id` so a stale handshake
    /// cannot burn a newer offer.
    pub fn failed_matching(&mut self, offer_id: u64) {
        if self
            .offer
            .as_ref()
            .is_some_and(|offer| offer.offer_id == offer_id)
        {
            self.failed();
        }
    }

    /// A device paired with `offer_id`: consumes it only if it is still active and unexpired.
    pub fn consume_matching(&mut self, offer_id: u64, now: i64) -> bool {
        self.drop_if_expired(now);
        if self
            .offer
            .as_ref()
            .is_some_and(|offer| offer.offer_id == offer_id)
        {
            self.offer = None;
            true
        } else {
            false
        }
    }

    /// A device paired with it: the secret is spent.
    pub fn consume(&mut self) {
        self.offer = None;
    }

    pub fn cancel(&mut self) {
        self.offer = None;
    }

    /// Expiry of the open offer, `None` with none open (or an expired one, dropped here).
    pub fn expires_at(&mut self, now: i64) -> Option<i64> {
        self.drop_if_expired(now);
        self.offer.as_ref().map(|offer| offer.expires_at)
    }

    fn drop_if_expired(&mut self, now: i64) {
        if self
            .offer
            .as_ref()
            .is_some_and(|offer| now >= offer.expires_at)
        {
            self.offer = None;
        }
    }
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod pairing_tests;
