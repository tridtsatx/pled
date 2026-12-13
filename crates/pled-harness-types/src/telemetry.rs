//! Telemetry on the wire between the daemon and its clients: what the Privacy settings
//! and `/telemetry` show (`Request::Telemetry*`, `Reply::TelemetryStatus`). The report
//! itself is `pled-harness-telemetry-wire`'s.

use serde::{Deserialize, Serialize};

/// Where opt-in anonymous telemetry stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryStatus {
    /// `telemetry.enabled`: while off nothing is counted, stored or sent.
    pub enabled: bool,
    /// The anonymous id (lowercase hex), once telemetry has been enabled.
    #[serde(default)]
    pub id: Option<String>,
    /// The user's page on the server: the reports sent under `id`, with a delete button.
    #[serde(default)]
    pub page_url: Option<String>,
    /// Unix seconds of the last report the server accepted.
    #[serde(default)]
    pub last_sent: Option<u64>,
}

/// The one-sentence offer every front end shows next to the switch.
pub const TELEMETRY_BLURB: &str = "Send anonymous usage stats: which models and tools you use, how often they succeed, crashes and your system type. Never your code, prompts, paths or commands.";

/// What a report holds, field by field: the "What is sent" list.
pub const TELEMETRY_FIELDS: [&str; 7] = [
    "Models and providers with turn and failure counts (custom providers and endpoints are just \"custom\")",
    "Per tool: calls and failures (MCP and plugin tools only as \"mcp\" and \"plugin\"); never arguments",
    "Bash: runs and failures; never the commands",
    "Error kinds with counts; never error messages",
    "Crash locations in Pled Harness's own source (file and line); never the panic message",
    "System: OS, kernel release, distro, libc, display server, CPU level and features, cores, RAM",
    "Pled Harness version, commit, build variant and frontend types used",
];
