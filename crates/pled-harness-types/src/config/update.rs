//! `[update]`: release detection and automatic updating.
//!
//! ```toml
//! [update]
//! check = true      # look for a newer release at daemon start and at most once a day
//! auto = false      # download, verify and install it (release builds only)
//! channel = "stable" # "stable" or "nightly"
//! base_url = "https://pled.sh"
//! ```

use serde::{Deserialize, Serialize};

/// Where releases are published unless `update.base_url` says otherwise.
pub const DEFAULT_UPDATE_BASE_URL: &str = "https://pled.sh";

/// Release channel for checks, automatic updates, and explicit switches/rollbacks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Nightly,
}

impl UpdateChannel {
    pub const OPTIONS: &'static [&'static str] = &["stable", "nightly"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(Self::Stable),
            "nightly" => Some(Self::Nightly),
            _ => None,
        }
    }
}

impl std::fmt::Display for UpdateChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateConfig {
    /// Ask the release server for the newest version: once when the daemon starts, then
    /// at most once per 24 hours, when a turn ends (never on a timer).
    pub check: bool,
    /// Install a newer release by itself when no turn is running. Release builds only;
    /// takes effect with `check`.
    pub auto: bool,
    /// Which release channel to track (`stable` or `nightly`).
    pub channel: UpdateChannel,
    /// The release server (`/downloads.json`, `/download/<file>`, `/download/nightly/`).
    pub base_url: String,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            check: true,
            auto: false,
            channel: UpdateChannel::Stable,
            base_url: DEFAULT_UPDATE_BASE_URL.to_string(),
        }
    }
}
