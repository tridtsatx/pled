//! The anonymous telemetry report: what an opted-in Pled Harness sends to
//! `POST /v1/telemetry/{id}` and what the relay stores and shows at `/telemetry/{id}`.
//!
//! Counts and coarse facts only: no prompts, file paths, commands, arguments, error
//! messages, hostnames or IP addresses. `id` is a random 256-bit value the user's Pled Harness
//! generated ([`valid_id`]); it is the only key to read or delete the stored reports, so it
//! must not be guessable.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use serde::{Deserialize, Serialize};

pub mod reports;

pub use reports::*;

#[cfg(test)]
mod lib_tests;

/// Version of [`Report`]; the relay refuses other versions.
pub const SCHEMA: u32 = 1;
/// Largest report body the relay accepts.
pub const MAX_REPORT_BYTES: usize = 64 * 1024;
/// Caps a sender keeps to, and the relay enforces.
pub const MAX_LIST: usize = 64;
pub const MAX_STR: usize = 96;

/// Hex digits of a telemetry id: 256 random bits.
pub const ID_HEX_LEN: usize = 64;

fn lower_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Telemetry ids are 256 random bits as [`ID_HEX_LEN`] lowercase hex digits.
pub fn valid_id(id: &str) -> bool {
    lower_hex(id, ID_HEX_LEN)
}

/// Hex digits of a heartbeat token: 128 random bits.
pub const ALIVE_TOKEN_HEX_LEN: usize = 32;
/// Largest `POST /v1/alive` body the relay reads.
pub const MAX_ALIVE_BYTES: usize = 256;

/// Heartbeat tokens are 128 random bits as [`ALIVE_TOKEN_HEX_LEN`] lowercase hex digits.
pub fn valid_alive_token(token: &str) -> bool {
    lower_hex(token, ALIVE_TOKEN_HEX_LEN)
}

/// The body of `POST /v1/alive`: "an install is active today". The token is random and new
/// every UTC day, so the server can count tokens but cannot link one day to the next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alive {
    pub token: String,
}

/// The body of `GET /v1/alive`: installs seen in the last 24 hours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AliveCount {
    pub count: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub schema: u32,
    /// Unix seconds: when this period of counting started and ended.
    pub period_start: u64,
    pub period_end: u64,
    pub app: App,
    pub system: System,
    #[serde(default)]
    pub models: Vec<ModelUse>,
    #[serde(default)]
    pub tools: Vec<ToolUse>,
    #[serde(default)]
    pub bash: Counts,
    #[serde(default)]
    pub errors: Vec<ErrorCount>,
    #[serde(default)]
    pub crashes: Vec<Crash>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// `CARGO_PKG_VERSION`, e.g. `1.2.0`.
    pub version: String,
    /// Short commit of the build.
    pub commit: String,
    /// Release build: `v2`, `v3`, `v4`, `musl` or `macos`; anything else is `dev`.
    pub variant: String,
    /// Frontends used in the period: `gui`, `acp`, `run`, `remote`.
    /// Strings remain open-ended so older reports stay readable.
    #[serde(default)]
    pub frontends: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct System {
    /// `linux`, `macos`, `android`, ...
    pub os: String,
    /// Kernel release (`uname -r`), e.g. `6.8.0-45-generic`.
    pub kernel: String,
    /// `ID` from `/etc/os-release` (e.g. `void`, `ubuntu`), when known.
    #[serde(default)]
    pub distro: Option<String>,
    /// `glibc`, `musl` or `macos`.
    pub libc: String,
    #[serde(default)]
    pub libc_version: Option<String>,
    /// `wayland`, `x11`, `macos`, `windows` or `none` (a headless process).
    pub display: String,
    /// `x86-64-v4`, `x86-64-v3`, `x86-64-v2`, `x86-64`, `arm64`, ...
    pub cpu_level: String,
    /// A fixed subset of CPU features the builds care about (`avx2`, `avx512f`, ...).
    #[serde(default)]
    pub cpu_features: Vec<String>,
    pub cores: u32,
    /// Total RAM rounded to GiB.
    pub ram_gib: u32,
}

/// Turns of one model in the period. Provider and model are catalog ids; a custom
/// provider is reported as `custom` and its model as `custom`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelUse {
    pub provider: String,
    pub model: String,
    pub turns: u32,
    pub failed_turns: u32,
}

/// Calls of one built-in tool (MCP and plugin tools are counted as `mcp` / `plugin`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolUse {
    pub tool: String,
    pub calls: u32,
    pub failed: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    pub runs: u32,
    pub failed: u32,
}

/// How often an error of one kind happened: a stable kind name (an error enum
/// variant such as `provider_rate_limited`), never its message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorCount {
    pub kind: String,
    pub count: u32,
}

/// A panic: where in Pled Harness's own source it happened (`crates/x/src/y.rs:12`), in which
/// version, and when. No message (it can hold paths or user text).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crash {
    pub at: u64,
    pub location: String,
    pub version: String,
}

pub(crate) fn check_app(app: &App) -> Result<(), String> {
    if app.frontends.len() > MAX_LIST {
        return Err(format!("frontends has more than {MAX_LIST} entries"));
    }
    check_strs(
        [
            app.version.as_str(),
            app.commit.as_str(),
            app.variant.as_str(),
        ]
        .into_iter()
        .chain(app.frontends.iter().map(String::as_str)),
    )
}

pub(crate) fn check_system(system: &System) -> Result<(), String> {
    if system.cpu_features.len() > MAX_LIST {
        return Err(format!("cpu_features has more than {MAX_LIST} entries"));
    }
    check_strs(
        [
            system.os.as_str(),
            system.kernel.as_str(),
            system.libc.as_str(),
            system.display.as_str(),
            system.cpu_level.as_str(),
        ]
        .into_iter()
        .chain(system.distro.as_deref())
        .chain(system.libc_version.as_deref())
        .chain(system.cpu_features.iter().map(String::as_str)),
    )
}

fn check_strs<'a>(strs: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    for s in strs {
        if s.len() > MAX_STR {
            return Err(format!("a value is longer than {MAX_STR} bytes: {s:.24}…"));
        }
    }
    Ok(())
}

impl Report {
    /// Checks the caps a sender must keep to: schema, list lengths, string lengths.
    pub fn check(&self) -> Result<(), String> {
        if self.schema != SCHEMA {
            return Err(format!("schema {} is not {SCHEMA}", self.schema));
        }
        check_app(&self.app)?;
        check_system(&self.system)?;
        let lists = [
            ("models", self.models.len()),
            ("tools", self.tools.len()),
            ("errors", self.errors.len()),
            ("crashes", self.crashes.len()),
        ];
        if let Some((name, _)) = lists.iter().find(|(_, n)| *n > MAX_LIST) {
            return Err(format!("{name} has more than {MAX_LIST} entries"));
        }
        let mut strs: Vec<&str> = Vec::new();
        for m in &self.models {
            strs.extend([m.provider.as_str(), m.model.as_str()]);
        }
        strs.extend(self.tools.iter().map(|t| t.tool.as_str()));
        strs.extend(self.errors.iter().map(|e| e.kind.as_str()));
        for c in &self.crashes {
            strs.extend([c.location.as_str(), c.version.as_str()]);
        }
        check_strs(strs)
    }
}
