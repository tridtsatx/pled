//! Remote control on the wire: the daemon's link to the relay, the devices paired
//! with it and the one-time pairing offer (`Request::Remote*`, `Reply::Remote*`,
//! `Event::RemoteStatus`). The crypto and the relay client live in `pled-harness-remote`;
//! this module is the data both the daemon and the front ends read.

use serde::{Deserialize, Serialize};

/// Longest device name kept (characters).
pub const REMOTE_DEVICE_NAME_MAX_CHARS: usize = 48;
/// Most devices one Pled Harness installation pairs with.
pub const REMOTE_MAX_DEVICES: usize = 16;
/// Longest relay URL accepted.
pub const REMOTE_RELAY_URL_MAX_CHARS: usize = 256;
/// Seconds a pairing offer stays valid.
pub const REMOTE_PAIRING_TTL_SECS: i64 = 600;

/// Where the daemon's connection to the relay stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteLinkState {
    /// `remote.enabled = false`: no connection, no timers.
    #[default]
    Off,
    /// Dialling the relay.
    Connecting,
    /// Joined the relay's room; devices can reach this daemon.
    Connected,
    /// The last attempt failed; the next one waits out its backoff.
    Retrying,
}

/// Whether a pairing offer can be opened now, as every front end that starts pairing
/// asks it: remote control off, the relay link coming up, up, or failing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairReadiness {
    /// `remote.enabled` is off: pairing has to turn it on first.
    Off,
    /// On, the link is still being established.
    Connecting,
    /// On and joined the relay: a device can pair.
    Ready,
    /// On, but the last attempt to reach the relay failed (`RemoteStatus::detail` says why).
    Unreachable,
}

/// One paired device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteDeviceInfo {
    /// Stable id: the first 16 hex digits of BLAKE2s(device public key).
    pub id: String,
    pub name: String,
    /// The device's static X25519 public key, base64url without padding.
    pub public_key: String,
    /// Unix seconds.
    pub paired_at: i64,
    /// Unix seconds of the last session that ended or started; `None` before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<i64>,
    /// A session of this device is open right now.
    #[serde(default)]
    pub connected: bool,
}

/// The daemon's remote-control state (`Reply::RemoteStatus`, `Event::RemoteStatus`).
/// Never carries a secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteStatus {
    pub enabled: bool,
    pub link: RemoteLinkState,
    pub relay_url: String,
    /// The relay room this installation listens in; `None` until the host key exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Why the link is down (`Retrying`) or what stopped it; `None` when fine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default)]
    pub devices: Vec<RemoteDeviceInfo>,
    /// Unix seconds when the open pairing offer expires; `None` with no offer open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing_expires_at: Option<i64>,
}

impl RemoteStatus {
    /// Where this state stands for starting a pairing.
    pub fn pair_readiness(&self) -> PairReadiness {
        match (self.enabled, self.link) {
            (false, _) => PairReadiness::Off,
            (true, RemoteLinkState::Connected) => PairReadiness::Ready,
            (true, RemoteLinkState::Retrying) => PairReadiness::Unreachable,
            (true, RemoteLinkState::Off | RemoteLinkState::Connecting) => PairReadiness::Connecting,
        }
    }
}

/// The one-time offer a new device needs (`Reply::RemotePairing`): shown as a QR code
/// and as the copyable `code`. The secret lives only in the daemon's memory and in
/// this reply; it is single use and expires at `expires_at`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePairing {
    pub relay_url: String,
    pub room_id: String,
    /// The host's static X25519 public key, base64url without padding.
    pub host_key: String,
    /// The pairing secret (Noise PSK), base64url without padding.
    pub secret: String,
    /// Unix seconds.
    pub expires_at: i64,
    /// All of it as one text: what the QR code holds and what a user can paste.
    pub code: String,
}

impl std::fmt::Debug for RemotePairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemotePairing")
            .field("relay_url", &self.relay_url)
            .field("room_id", &self.room_id)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// Whether `url` is a relay address Pled Harness accepts: `wss://host[:port][/path]`, or
/// `ws://` for a loopback host (tests, a relay on the same machine). No query, no
/// fragment, no credentials.
pub fn validate_relay_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("empty relay URL".to_string());
    }
    if url.chars().count() > REMOTE_RELAY_URL_MAX_CHARS {
        return Err(format!(
            "relay URL longer than {REMOTE_RELAY_URL_MAX_CHARS} characters"
        ));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("relay URL contains whitespace".to_string());
    }
    let (secure, rest) = if let Some(rest) = url.strip_prefix("wss://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("ws://") {
        (false, rest)
    } else {
        return Err("relay URL must start with wss://".to_string());
    };
    if rest.contains(['?', '#', '@']) {
        return Err("relay URL takes no query, fragment or credentials".to_string());
    }
    let authority = rest.split('/').next().unwrap_or("");
    let host = match authority.strip_prefix('[') {
        // `[::1]:8080`
        Some(bracketed) => bracketed.split(']').next().unwrap_or(""),
        None => authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host),
    };
    if host.is_empty() {
        return Err("relay URL has no host".to_string());
    }
    if !secure && !matches!(host, "localhost" | "127.0.0.1" | "::1") {
        return Err("ws:// is for loopback only; use wss://".to_string());
    }
    Ok(())
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod remote_tests;
