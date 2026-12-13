//! `[update]`: release detection and automatic updating.
//!
//! ```toml
//! [update]
//! check = true   # look for a newer release at daemon start and at most once a day
//! auto = false   # download, verify and install it (release builds only)
//! base_url = "https://pled.sh"
//! ```

use serde::{Deserialize, Serialize};

/// Where releases are published unless `update.base_url` says otherwise.
pub const DEFAULT_UPDATE_BASE_URL: &str = "https://pled.sh";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateConfig {
    /// Ask the release server for the newest version: once when the daemon starts, then
    /// at most once per 24 hours, when a turn ends (never on a timer).
    pub check: bool,
    /// Install a newer release by itself when no turn is running. Release builds only;
    /// takes effect with `check`.
    pub auto: bool,
    /// The release server (`/downloads.json`, `/download/<file>`).
    pub base_url: String,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            check: true,
            auto: false,
            base_url: DEFAULT_UPDATE_BASE_URL.to_string(),
        }
    }
}
