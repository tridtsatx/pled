//! `[telemetry]`: anonymous usage statistics (off by default) and the heartbeat (on by default).
//!
//! ```toml
//! [telemetry]
//! enabled = false
//! heartbeat = true
//! url = "https://pled.sh"
//! ```

use serde::{Deserialize, Serialize};

/// The server telemetry goes to unless `telemetry.url` says otherwise.
pub const DEFAULT_TELEMETRY_URL: &str = "https://pled.sh";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TelemetryConfig {
    /// Count which models and tools are used, how often they fail, crashes and the
    /// system type, and send one anonymous report a day. Never code, prompts, paths
    /// or commands.
    pub enabled: bool,
    /// Tell the server, at most once an hour while you use Pled Harness, that an install is
    /// active: one random token that changes every UTC day, nothing else. It feeds the
    /// "active today" count on pled.sh and is independent of `enabled`.
    pub heartbeat: bool,
    /// Base URL of the server that stores the reports.
    pub url: String,
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            heartbeat: true,
            url: DEFAULT_TELEMETRY_URL.to_string(),
        }
    }
}
