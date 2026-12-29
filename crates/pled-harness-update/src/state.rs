//! What survives a daemon restart: when the release server was last asked and what it
//! answered. One small JSON file in the state dir.

use std::path::Path;

use pled_harness_types::UpdateChannel;
use serde::{Deserialize, Serialize};

/// The server is asked at most this often.
pub const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckState {
    /// Start of the last request, including a failure or an interrupted check.
    #[serde(default)]
    pub attempted_at: Option<i64>,
    /// Unix seconds of the last successful answer.
    #[serde(default)]
    pub checked_at: Option<i64>,
    /// The newest version for this variant the server listed then.
    #[serde(default)]
    pub latest: Option<String>,
    /// Channel that produced the saved check.
    #[serde(default)]
    pub channel: UpdateChannel,
}

impl CheckState {
    /// The saved state; a missing or damaged file is a state that never checked.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes through a temp file and a rename, so a crash leaves the old state.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    /// Whether the server may be asked at `now` (unix seconds): never asked, asked a day
    /// ago, or the clock went back. Older files only have the last successful check.
    pub fn due(&self, now: i64) -> bool {
        self.attempted_at
            .or(self.checked_at)
            .is_none_or(|at| now < at || now.saturating_sub(at) >= CHECK_INTERVAL_SECS)
    }

    /// Records an answer received at `now`.
    pub fn record(&mut self, now: i64, latest: Option<String>) {
        self.checked_at = Some(now);
        self.latest = latest;
    }
}
