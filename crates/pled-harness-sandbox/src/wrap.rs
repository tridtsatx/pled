//! `wrap_command`: put one subprocess pled is about to spawn (bash tool,
//! background task, MCP stdio server) inside the OS sandbox its policy asks for.

#[cfg(unix)]
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use pled_harness_i18n::t;
use pled_harness_types::{NetworkPolicy, SandboxPolicy};

use crate::os_status::OsSandboxStatus;

#[cfg(not(windows))]
type WrappedCommand = Command;

fn plain(command: Command) -> WrappedCommand {
    #[cfg(windows)]
    let command = WrappedCommand::Plain(command);
    command
}
#[cfg(windows)]
use crate::windows::WindowsCommand as WrappedCommand;

#[cfg(not(windows))]
/// How a sandboxed command reaches pled's domain-filtering proxy: the unix
/// socket the daemon listens on, and the `pled` binary that relays
/// `127.0.0.1:PORT` (inside the sandbox's own network namespace) to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetBridge {
    pub socket: PathBuf,
    pub exe: PathBuf,
}

#[cfg(windows)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetBridge {
    pub port: u16,
}

#[cfg(windows)]
impl NetBridge {
    /// The session proxy already listens on the child's loopback interface.
    pub fn loopback(port: u16) -> Self {
        Self { port }
    }
}

#[cfg(not(windows))]
impl NetBridge {
    /// Loopback port of the relay inside the sandbox. Every sandbox has its own
    /// network namespace, so a fixed port never collides.
    pub const PORT: u16 = 3128;

    pub fn new(socket: PathBuf, exe: PathBuf) -> Self {
        Self { socket, exe }
    }
}

/// Why a command cannot be started inside the sandbox.
#[derive(Debug, thiserror::Error)]
pub enum WrapError {
    /// `strict` mode and no OS sandbox: refuse rather than run unconfined.
    #[error("{}", t!("common-sandbox-strict-unavailable", reason = .reason.as_str()))]
    Unavailable { reason: String },
    /// The policy allows named hosts only, but no proxy bridge was supplied.
    #[error("{}", t!("sandbox-proxy-missing"))]
    ProxyMissing,
    /// The sandbox could not be assembled for this command.
    #[error("{}", t!("sandbox-setup-failed", error = .0.as_str()))]
    Setup(String),
}

/// A session's policy plus its proxy bridge: what a spawn site holds.
#[derive(Clone, Debug)]
pub struct SandboxLaunch {
    pub policy: Arc<SandboxPolicy>,
    pub bridge: Option<NetBridge>,
}

impl SandboxLaunch {
    pub fn new(policy: Arc<SandboxPolicy>, bridge: Option<NetBridge>) -> Self {
        Self { policy, bridge }
    }

    /// See [`wrap_command`].
    pub fn wrap(&self, command: Command) -> Result<WrappedCommand, WrapError> {
        wrap_command(&self.policy, self.bridge.as_ref(), command)
    }
}

/// The OS sandbox status of this process, probing on first call.
pub fn probe_os_sandbox() -> OsSandboxStatus {
    probe_inner().1.clone()
}

#[cfg(target_os = "linux")]
fn probe_inner() -> &'static (Option<PathBuf>, OsSandboxStatus) {
    crate::linux::probe::probe()
}

#[cfg(target_os = "macos")]
fn probe_inner() -> &'static (Option<PathBuf>, OsSandboxStatus) {
    crate::macos::probe::probe()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn probe_inner() -> &'static (Option<PathBuf>, OsSandboxStatus) {
    static NONE: std::sync::OnceLock<(Option<PathBuf>, OsSandboxStatus)> =
        std::sync::OnceLock::new();
    NONE.get_or_init(|| {
        #[cfg(windows)]
        let status = crate::windows::probe();
        #[cfg(not(windows))]
        let status = OsSandboxStatus::unavailable(t!("sandbox-probe-unsupported"));
        crate::os_status::report_os_sandbox(status.clone());
        (None, status)
    })
}

/// Rewrite `command` so it runs confined by `policy`.
///
/// - `off` mode: returned unchanged.
/// - Otherwise the OS sandbox is probed once per process
///   ([`probe_os_sandbox`]). Available: the command becomes
///   `bwrap <mounts> -- <program> <args>` (Linux) or
///   `/usr/bin/sandbox-exec -p <profile> -- <program> <args>` (macOS) with the
///   same environment and working directory. Unavailable: `strict` fails with
///   [`WrapError::Unavailable`]; `default` runs it unwrapped (the caller shows
///   the degraded state from [`os_sandbox_status`](crate::os_sandbox_status)).
/// - `NetworkPolicy::Allowlist` needs `bridge`.
///
/// Only program, arguments, environment and working directory are carried
/// over: set stdio, process group, `pre_exec` and the like on the returned
/// command, not on the input.
/// On Windows the result is a launch plan, not a spawnable plain command:
/// the restricted token and job must be applied at process creation.
pub fn wrap_command(
    policy: &SandboxPolicy,
    bridge: Option<&NetBridge>,
    command: Command,
) -> Result<WrappedCommand, WrapError> {
    if !policy.is_enforced() {
        return Ok(plain(command));
    }
    // Resolution's fail-safe policy has no roots. Refuse even if a failed
    // Windows probe would otherwise allow a bare default-mode launch.
    #[cfg(windows)]
    if policy.writable_roots.is_empty() {
        return Err(WrapError::Setup(t!("common-sandbox-windows-no-roots")));
    }
    if let OsSandboxStatus::Unavailable { reason } = probe_os_sandbox() {
        return if policy.os_sandbox_required() {
            Err(WrapError::Unavailable { reason })
        } else {
            Ok(plain(command))
        };
    }
    if matches!(policy.network, NetworkPolicy::Allowlist(_)) && bridge.is_none() {
        return Err(WrapError::ProxyMissing);
    }
    wrap_available(policy, bridge, command)
}

#[cfg(target_os = "linux")]
fn wrap_available(
    policy: &SandboxPolicy,
    bridge: Option<&NetBridge>,
    command: Command,
) -> Result<Command, WrapError> {
    use crate::linux::argv::{ArgvInput, build_argv, host_root_links};

    let Some(bwrap) = probe_inner().0.as_ref() else {
        return Ok(command);
    };
    let cwd = command
        .get_current_dir()
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| policy.project_root.clone());
    let args: Vec<OsString> = command.get_args().map(OsString::from).collect();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let bridge = bridge.filter(|_| matches!(policy.network, NetworkPolicy::Allowlist(_)));
    let argv = build_argv(&ArgvInput {
        policy,
        cwd: &cwd,
        home: home.as_deref(),
        root_links: &host_root_links(),
        bridge,
        program: command.get_program(),
        args: &args,
    });
    let mut wrapped = Command::new(bwrap);
    wrapped.args(argv).current_dir(&cwd);
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => wrapped.env(name, value),
            None => wrapped.env_remove(name),
        };
    }
    scrub_loader_env(&mut wrapped);
    Ok(wrapped)
}

/// Variables that make the dynamic loader or libc load code or files from a
/// path the caller names. A sandboxed command never inherits them, from the
/// daemon's environment or from the spawn site: a preloaded library from
/// outside the sandbox either fails to load or runs in every process of it.
#[cfg(unix)]
const LOADER_ENV: &[&str] = &[
    "GCONV_PATH",
    "GETCONF_DIR",
    "HOSTALIASES",
    "LOCPATH",
    "MALLOC_TRACE",
    "NLSPATH",
    "RESOLV_HOST_CONF",
];
#[cfg(unix)]
const LOADER_ENV_PREFIXES: &[&str] = &["LD_", "DYLD_"];

/// Remove [`LOADER_ENV`] and every `LD_*` / `DYLD_*` variable from `command`'s
/// child environment (inherited ones included).
#[cfg(unix)]
pub(crate) fn scrub_loader_env(command: &mut Command) {
    let inherited = std::env::vars_os().map(|(name, _)| name);
    let explicit: Vec<OsString> = command
        .get_envs()
        .map(|(name, _)| name.to_owned())
        .collect();
    for name in inherited.chain(explicit) {
        let text = name.to_string_lossy();
        if LOADER_ENV.contains(&&*text) || LOADER_ENV_PREFIXES.iter().any(|p| text.starts_with(p)) {
            command.env_remove(&name);
        }
    }
}

#[cfg(target_os = "macos")]
fn wrap_available(
    policy: &SandboxPolicy,
    bridge: Option<&NetBridge>,
    command: Command,
) -> Result<Command, WrapError> {
    let Some(sandbox_exec) = probe_inner().0.as_ref() else {
        return Ok(command);
    };
    crate::macos::wrap::wrap(sandbox_exec, policy, bridge, command)
}

#[cfg(windows)]
use crate::windows::wrap_available;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn wrap_available(
    _policy: &SandboxPolicy,
    _bridge: Option<&NetBridge>,
    command: Command,
) -> Result<Command, WrapError> {
    Ok(command)
}

#[cfg(all(test, unix))]
#[path = "wrap_tests.rs"]
mod wrap_tests;
