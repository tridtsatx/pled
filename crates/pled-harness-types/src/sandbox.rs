//! The resolved sandbox policy of one session: the single contract the
//! enforcement layers consume (OS runners for bash, background tasks and MCP
//! stdio servers; in-process path checks for the built-in file tools).
//!
//! Pure data. Producing it from the configuration, the project file and the
//! built-in lists, and checking paths against it, lives in `pled-harness-sandbox`.
//!
//! Every path is absolute and canonical (symlinks resolved) as of resolution
//! time, except that a root may not exist yet (a cache nobody has created).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::SandboxMode;

/// What an operation does to a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Read file contents or list a directory.
    Read,
    /// Create, modify, delete or rename.
    Write,
}

impl Access {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

/// Which paths a session may read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadScope {
    /// Everything except `denied_read`.
    Everywhere,
    /// Only `read_only_roots` and `writable_roots` (minus `denied_read`).
    Listed,
}

/// Network access inside the sandbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkPolicy {
    /// Unrestricted.
    Full,
    /// No IP network. Explicit local Unix socket grants still apply.
    Blocked,
    /// Only these hosts, through pled's proxy: `example.com` or
    /// `*.example.com`, lowercase, deduplicated, never empty (an empty list
    /// resolves to [`NetworkPolicy::Blocked`]).
    Allowlist(Vec<String>),
}

/// The resolved policy of one session.
///
/// Rules every consumer applies, in this order:
/// 1. `mode == Off`: allow everything ([`SandboxPolicy::is_enforced`]).
/// 2. A path under `denied_read` (or equal to it) is neither readable nor writable.
/// 3. Write: not under `denied_write`, and under one of `writable_roots`.
/// 4. Read with [`ReadScope::Listed`]: under `read_only_roots` or `writable_roots`.
///
/// "Under" is component-wise containment of canonical paths, so `/a/bc` is not
/// under `/a/b`. Ancestors of a denied path stay readable (a directory listing
/// shows names); only the denied subtree is cut.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxPolicy {
    pub mode: SandboxMode,
    /// The session's working directory; always covered by `writable_roots`
    /// (possibly by an allowed ancestor) unless `mode` is `Off`.
    pub project_root: PathBuf,
    /// Per-session private tmp dir (`TMPDIR`/`TMP`/`TEMP` point here; a Linux
    /// runner may also bind it over `/tmp`). Writable. Created by the caller.
    pub tmp_dir: PathBuf,
    /// Writable trees: project, tmp, allowed dirs and (default mode) the toolchain caches.
    pub writable_roots: Vec<PathBuf>,
    /// Trees visible read-only when `read_scope` is `Listed` (system dirs,
    /// allowed dirs, pled's own spool dirs). With `ReadScope::Everywhere`,
    /// Windows retains explicit grants for its restricted token's second ACL check.
    pub read_only_roots: Vec<PathBuf>,
    pub read_scope: ReadScope,
    /// Secrets and user denies: unreadable and unwritable, wins over every allow.
    pub denied_read: Vec<PathBuf>,
    /// Read-only carve-outs inside writable roots (`.pled/sandbox.toml`,
    /// `.git/hooks`, pled's own config). Readable unless also in `denied_read`;
    /// not modifiable, deletable or renameable — nor is any ancestor.
    pub denied_write: Vec<PathBuf>,
    pub network: NetworkPolicy,
    /// Runtime-only endpoint for `pled mcp` in session commands, never stdio servers.
    /// A read grant alone must not authorize connecting to an arbitrary Unix socket.
    #[serde(skip)]
    pub daemon_socket: Option<PathBuf>,
    /// Path comparison ignores case (macOS volumes are case-insensitive by default).
    pub case_insensitive_paths: bool,
}

impl SandboxPolicy {
    /// The policy of `mode = "off"`: nothing is confined.
    pub fn off(project_root: PathBuf, tmp_dir: PathBuf) -> Self {
        Self {
            mode: SandboxMode::Off,
            project_root,
            tmp_dir,
            writable_roots: Vec::new(),
            read_only_roots: Vec::new(),
            read_scope: ReadScope::Everywhere,
            denied_read: Vec::new(),
            denied_write: Vec::new(),
            network: NetworkPolicy::Full,
            daemon_socket: None,
            case_insensitive_paths: false,
        }
    }

    /// Whether anything is confined at all.
    pub fn is_enforced(&self) -> bool {
        match self.mode {
            SandboxMode::Off => false,
            SandboxMode::Default | SandboxMode::Strict => true,
        }
    }

    /// Whether the OS layer (bwrap / Seatbelt) is mandatory: when it cannot be
    /// created (nested sandbox, missing `bwrap`) the session must refuse to run
    /// commands. `default` mode degrades to in-process checks plus a warning.
    pub fn os_sandbox_required(&self) -> bool {
        match self.mode {
            SandboxMode::Strict => true,
            SandboxMode::Off | SandboxMode::Default => false,
        }
    }
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod sandbox_tests;
