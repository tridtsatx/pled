//! `[remote]`: remote control through the relay. Off by default.
//!
//! ```toml
//! [remote]
//! enabled = false
//! relay_url = "wss://pled.sh/v1/relay"
//! ```

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The relay Pled Harness uses unless `remote.relay_url` says otherwise.
pub const DEFAULT_REMOTE_RELAY_URL: &str = "wss://pled.sh/v1/relay";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConfig {
    /// Keep one outbound connection to the relay so paired devices can reach this daemon.
    pub enabled: bool,
    pub relay_url: String,
    /// Optional loopback TCP address (`ip:port`, port `0` allowed) for local pairing/control.
    #[serde(default)]
    pub local_listen: Option<String>,
    /// Additional root directories exposed to remote sessions.
    #[serde(default)]
    pub allowed_roots: Vec<PathBuf>,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            relay_url: DEFAULT_REMOTE_RELAY_URL.to_string(),
            local_listen: None,
            allowed_roots: Vec::new(),
        }
    }
}
