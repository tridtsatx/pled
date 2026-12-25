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
    /// Loopback TCP address this daemon listens on for local pairing/control; `None` when disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_listen: Option<String>,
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
/// fragment, no credentials, no backslashes, no leading/trailing whitespace.
pub fn validate_relay_url(url: &str) -> Result<(), String> {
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
    if url.contains('\\') {
        return Err("relay URL contains backslash".to_string());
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
    let (host, bracketed_ipv6) = if let Some(bracketed) = authority.strip_prefix('[') {
        // `[::1]:8080`
        let Some((inner, tail)) = bracketed.split_once(']') else {
            return Err("relay URL has unclosed IPv6 bracket".to_string());
        };
        if let Some(port) = tail.strip_prefix(':') {
            if !valid_port(port) {
                return Err("relay URL has invalid port".to_string());
            }
        } else if !tail.is_empty() {
            return Err("relay URL has invalid IPv6 authority".to_string());
        }
        if inner.parse::<std::net::Ipv6Addr>().is_err() {
            return Err("relay URL has invalid IPv6 host".to_string());
        }
        (inner, true)
    } else {
        if authority.contains(['[', ']']) {
            return Err("relay URL has malformed brackets".to_string());
        }
        let host = match authority.rsplit_once(':') {
            Some((host, port)) => {
                if !valid_port(port) {
                    return Err("relay URL has invalid port".to_string());
                }
                host
            }
            None => authority,
        };
        if host.contains(':') {
            return Err("relay URL has unbracketed IPv6 host".to_string());
        }
        (host, false)
    };
    if host.is_empty() {
        return Err("relay URL has no host".to_string());
    }
    if !bracketed_ipv6 && !valid_dns_or_ipv4_host(host) {
        return Err("relay URL has invalid host".to_string());
    }
    if !secure {
        let allowed = if bracketed_ipv6 {
            host == "::1"
        } else {
            matches!(host, "localhost" | "127.0.0.1")
        };
        if !allowed {
            return Err("ws:// is for loopback only; use wss://".to_string());
        }
    }
    Ok(())
}

/// Whether `url` is a remote endpoint accepted by clients: any valid relay URL
/// ([`validate_relay_url`]), or a strict loopback `tcp://(127.0.0.1|localhost|[::1]):<port>`
/// with explicit port `1..=65535` and no path, query, fragment, credentials, whitespace,
/// or backslashes.
pub fn validate_remote_url(url: &str) -> Result<(), String> {
    let Some(rest) = url.strip_prefix("tcp://") else {
        return validate_relay_url(url);
    };
    if url.chars().count() > REMOTE_RELAY_URL_MAX_CHARS {
        return Err(format!(
            "remote URL longer than {REMOTE_RELAY_URL_MAX_CHARS} characters"
        ));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("remote URL contains whitespace".to_string());
    }
    if url.contains('\\') {
        return Err("remote URL contains backslash".to_string());
    }
    if rest.contains(['/', '?', '#', '@']) {
        return Err("tcp:// remote URL takes no path, query, fragment or credentials".to_string());
    }
    let port = rest
        .strip_prefix("[::1]:")
        .or_else(|| rest.strip_prefix("127.0.0.1:"))
        .or_else(|| rest.strip_prefix("localhost:"))
        .ok_or_else(|| {
            "tcp:// remote URL must use loopback host (127.0.0.1, localhost or [::1]) with explicit port"
                .to_string()
        })?;
    if !valid_port(port) {
        return Err("tcp:// remote URL has invalid port".to_string());
    }
    Ok(())
}

/// Validate a `[remote].local_listen` socket address: must parse as a loopback
/// `SocketAddr` (`127.0.0.0/8` or `::1`), with port `0..=65535` allowed so callers
/// can bind an ephemeral port such as `127.0.0.1:0`.
pub fn validate_local_listen(addr: &str) -> Result<std::net::SocketAddr, &'static str> {
    if addr.is_empty() {
        return Err("empty local_listen address");
    }
    if addr.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("local_listen address contains whitespace");
    }
    let parsed: std::net::SocketAddr = addr
        .parse()
        .map_err(|_| "local_listen must be a socket address with port (e.g. 127.0.0.1:0)")?;
    if !parsed.ip().is_loopback() {
        return Err("local_listen must use a loopback IP address");
    }
    Ok(parsed)
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|p| p > 0)
}

fn valid_dns_or_ipv4_host(host: &str) -> bool {
    !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains("..")
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod remote_tests;
