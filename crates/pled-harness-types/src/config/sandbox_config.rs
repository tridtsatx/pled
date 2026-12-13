//! `[sandbox]`: how far the commands and file tools the agent runs can reach.
//!
//! ```toml
//! [sandbox]
//! mode = "default"            # off | default | strict
//! network = "off"             # strict only: off | allowlist
//! allow_read = ["~/data"]     # strict: visible read-only (default mode reads everywhere)
//! allow_write = ["~/scratch"] # writable next to the project
//! deny_read = ["~/.config/rclone"]  # unreadable, on top of the built-in secret list
//! network_allow = ["crates.io", "*.github.com"]  # strict + allowlist
//!
//! [sandbox.presets]           # toolchains default on, credentials off
//! rust = true                 # node, python, go, java: caches writable, tools read-only
//! github_cli = false          # lifts the ~/.config/gh secret rule; npm_auth likewise
//! ```
//!
//! This is only the *shape* of the configuration. `pled-harness-sandbox` turns it, the
//! project's `.pled/sandbox.toml` and the built-in lists into a
//! [`SandboxPolicy`](crate::SandboxPolicy).

use serde::{Deserialize, Serialize};

pub use super::sandbox_presets::{SandboxPreset, SandboxPresets};

/// Longest accepted path or domain entry.
pub const MAX_ENTRY_CHARS: usize = 4096;
/// Most entries of one `[sandbox]` list that are used; later ones are ignored.
pub const MAX_LIST_ENTRIES: usize = 256;

/// How strongly commands and file tools are confined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxMode {
    /// No confinement at all.
    Off,
    /// Reads everywhere except the secret deny-list; writes only to the project,
    /// allowed directories, the session's private tmp and the toolchain caches;
    /// network on.
    #[default]
    Default,
    /// Only the system (read-only), the project, allowed directories and the
    /// private tmp are visible; the home directory is hidden; network off or
    /// allowlisted.
    Strict,
}

impl SandboxMode {
    pub const OPTIONS: &'static [&'static str] = &["off", "default", "strict"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Default => "default",
            Self::Strict => "strict",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "off" => Some(Self::Off),
            "default" => Some(Self::Default),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

/// Network access of `strict` mode. `default` and `off` always have the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxNetwork {
    /// No network inside the sandbox.
    #[default]
    Off,
    /// Only the hosts of `network_allow`, through pled's own proxy.
    Allowlist,
}

impl SandboxNetwork {
    pub const OPTIONS: &'static [&'static str] = &["off", "allowlist"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Allowlist => "allowlist",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "off" => Some(Self::Off),
            "allowlist" => Some(Self::Allowlist),
            _ => None,
        }
    }
}

/// The user's global `[sandbox]` section. The per-project `.pled/sandbox.toml`
/// is a separate, consent-gated layer (see `pled-harness-sandbox`).
///
/// Path entries are absolute, `~/...` or `$VAR/...`; they are expanded and
/// canonicalized when a session's policy is resolved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SandboxConfig {
    pub mode: SandboxMode,
    pub network: SandboxNetwork,
    /// Directories visible read-only in `strict` mode. No effect in `default`
    /// mode, which reads everywhere; never overrides a deny.
    pub allow_read: Vec<String>,
    /// Directories writable in addition to the project.
    pub allow_write: Vec<String>,
    /// Unreadable (and unwritable) on top of the built-in secret deny-list.
    pub deny_read: Vec<String>,
    /// Hosts reachable in `strict` mode with `network = "allowlist"`:
    /// `example.com` (that host) or `*.example.com` (its subdomains).
    pub network_allow: Vec<String>,
    /// Toolchain and credential presets.
    pub presets: SandboxPresets,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            mode: SandboxMode::Default,
            network: SandboxNetwork::Off,
            allow_read: Vec::new(),
            allow_write: Vec::new(),
            deny_read: Vec::new(),
            network_allow: Vec::new(),
            presets: SandboxPresets::default(),
        }
    }
}

/// Validate one path entry of a `[sandbox]` list or of `.pled/sandbox.toml`.
///
/// Config entries must be absolute (`/x`, `~`, `~/x`, `$VAR/x`); a project file
/// also allows paths relative to the project (`allow_relative`). `~user` is
/// not supported.
pub fn validate_path_entry(raw: &str, allow_relative: bool) -> Result<String, String> {
    let entry = raw.trim();
    if entry.is_empty() {
        return Err("path cannot be empty".to_owned());
    }
    if entry.chars().count() > MAX_ENTRY_CHARS {
        return Err(format!("path exceeds {MAX_ENTRY_CHARS} characters"));
    }
    if entry.chars().any(char::is_control) {
        return Err("path must not contain control characters".to_owned());
    }
    if entry.starts_with('~') && entry != "~" && !entry.starts_with("~/") {
        return Err("'~user' is not supported; use ~/ or an absolute path".to_owned());
    }
    let anchored = entry.starts_with(['/', '~', '$']) || std::path::Path::new(entry).is_absolute();
    if !anchored && !allow_relative {
        return Err("path must be absolute, start with ~/ or start with $VAR".to_owned());
    }
    Ok(entry.to_owned())
}

/// Why a sandbox network allowlist entry was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainError {
    InvalidHost,
    InvalidWildcardBase,
}

impl std::fmt::Display for DomainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidHost => {
                "expected a host or *.example.com without a scheme, port or empty labels"
            }
            Self::InvalidWildcardBase => {
                "use *.example.com; a wildcard cannot cover a public suffix or an IP address"
            }
        })
    }
}

impl std::error::Error for DomainError {}

/// A concrete host without the optional final root dot. Never a pattern.
pub fn valid_host(host: &str) -> bool {
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Normalize a `network_allow` pattern. Wildcards require a registrable domain,
/// not just a public suffix (including multi-label and private suffixes).
pub fn validate_domain(raw: &str) -> Result<String, DomainError> {
    let pattern = raw.trim();
    let pattern = pattern
        .strip_suffix('.')
        .unwrap_or(pattern)
        .to_ascii_lowercase();
    let wildcard = pattern.strip_prefix("*.");
    if !valid_host(wildcard.unwrap_or(&pattern)) {
        return Err(DomainError::InvalidHost);
    }
    if wildcard.is_some_and(|host| {
        psl::domain_str(host).is_none() || host.parse::<std::net::Ipv4Addr>().is_ok()
    }) {
        return Err(DomainError::InvalidWildcardBase);
    }
    Ok(pattern)
}

#[cfg(test)]
#[path = "sandbox_config_tests.rs"]
mod sandbox_config_tests;
