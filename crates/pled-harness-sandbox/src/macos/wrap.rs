//! The `sandbox-exec` command line for one subprocess.

use std::ffi::{OsStr, OsString};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

use pled_harness_types::{NetworkPolicy, ReadScope, SandboxPolicy};

use super::profile::{BridgeInput, build_profile};
use crate::linux::argv::proxy_env;
use crate::wrap::{NetBridge, WrapError, scrub_loader_env};

/// `sandbox-exec -p <profile> -D... -- [bridge --] program args`, with the
/// original environment and working directory plus `TMPDIR` and, under an
/// allowlist, the proxy variables.
///
/// There is no network namespace on macOS, so the relay cannot own a fixed
/// loopback port as it does inside bwrap: a free port is chosen per command
/// and is the only one the profile lets the command use.
pub(crate) fn wrap(
    sandbox_exec: &Path,
    policy: &SandboxPolicy,
    bridge: Option<&NetBridge>,
    command: Command,
) -> Result<Command, WrapError> {
    let cwd = command
        .get_current_dir()
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| policy.project_root.clone());
    let bridge = bridge.filter(|_| matches!(policy.network, NetworkPolicy::Allowlist(_)));
    let port = match bridge {
        Some(_) => Some(free_loopback_port()?),
        None => None,
    };
    let input = bridge.zip(port).map(|(bridge, port)| BridgeInput {
        socket: &bridge.socket,
        exe: &bridge.exe,
        port,
    });
    let profile = build_profile(policy, input.as_ref(), user_temp_dir().as_deref());

    let mut wrapped = Command::new(sandbox_exec);
    wrapped.args(profile.args());
    if let Some(input) = &input {
        wrapped.arg(input.exe).arg("sandbox-bridge");
        wrapped.arg("--socket").arg(input.socket);
        wrapped.arg("--port").arg(input.port.to_string());
        wrapped.arg("--");
    }
    wrapped.arg(command.get_program());
    wrapped.args(command.get_args());
    wrapped.current_dir(&cwd);
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => wrapped.env(name, value),
            None => wrapped.env_remove(name),
        };
    }
    for name in ["TMPDIR", "TMP", "TEMP"] {
        wrapped.env(name, policy.tmp_dir.as_os_str());
    }
    // HACK: git reads `~/.gitconfig` and `~/.config/git/config` and dies when
    // the read fails with anything but ENOENT/EACCES. A home hidden by Seatbelt
    // answers EPERM (bwrap's empty tmpfs answers ENOENT), so in `strict` mode
    // every `git` call would abort. Point the global config at nothing unless
    // the caller chose one. Remove when git tolerates EPERM for optional config
    // files, or when strict mode can make hidden paths look absent.
    let git_config_chosen = command
        .get_envs()
        .any(|(name, _)| name == "GIT_CONFIG_GLOBAL");
    match policy.read_scope {
        ReadScope::Listed if !git_config_chosen => {
            wrapped.env("GIT_CONFIG_GLOBAL", "/dev/null");
        }
        ReadScope::Listed | ReadScope::Everywhere => {}
    }
    if let Some(port) = port {
        for (name, value) in proxy_env(port) {
            wrapped.env(OsStr::new(name), OsString::from(value));
        }
    }
    scrub_loader_env(&mut wrapped);
    Ok(wrapped)
}

/// A loopback port nobody listens on right now. The relay binds it a moment
/// later; if another process takes it in between, the relay reports it and the
/// command exits 126 instead of running without its network path.
fn free_loopback_port() -> Result<u16, WrapError> {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|addr| addr.port())
        .map_err(|err| {
            WrapError::Setup(format!("no free loopback port for the proxy relay: {err}"))
        })
}

/// The user's system temp directory, `confstr(_CS_DARWIN_USER_TEMP_DIR)`.
#[cfg(target_os = "macos")]
fn user_temp_dir() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: `buf` is valid for `buf.len()` bytes, which is what confstr(3)
    // is told; it writes at most that many, NUL included.
    let len = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    // 0: no value; more than the buffer: truncated, so not trustworthy.
    if len == 0 || len > buf.len() {
        return None;
    }
    buf.truncate(len - 1);
    Some(PathBuf::from(OsString::from_vec(buf)))
}

/// Not macOS: the module is only built for its tests, nothing runs it.
#[cfg(not(target_os = "macos"))]
fn user_temp_dir() -> Option<PathBuf> {
    None
}
