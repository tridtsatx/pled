//! Unelevated command sandbox, adapted from OpenAI Codex's windows-sandbox-rs
//! (Apache-2.0, Copyright OpenAI). See `token.rs`, `acl.rs`, `process.rs`.
//! Pled owns the policy and the lifetime of one capability per job; no setup,
//! service or extra accounts. Codex's elevated backend with separate users and
//! firewall rules would be a possible follow-up for stronger isolation.

mod acl;
mod process;
mod token;

use std::io;
use std::os::windows::io::{HandleOrNull, OwnedHandle};
use std::process::Command;

use pled_harness_i18n::t;
use windows_sys::Win32::System::JobObjects::CreateJobObjectW;

use crate::{NetBridge, NetworkPolicy, OsSandboxStatus, SandboxMode, SandboxPolicy, WrapError};
use acl::Grants;
pub use process::{Child, Process};
use token::Token;

/// The prepared Windows command. A restricted launch cannot accidentally go
/// through `Command::spawn`, which always uses the daemon's primary token.
pub enum WindowsCommand {
    Plain(Command),
    Restricted(Box<RestrictedCommand>),
}

pub struct RestrictedCommand {
    command: Command,
    lease: Lease,
}

impl RestrictedCommand {
    /// Bind the task's separate CLI pipe to this launch's random S-1-5-21 SID.
    pub fn set_cli_endpoint(&mut self, path: &std::path::Path) -> [u32; 4] {
        self.command.env("PLED_SOCKET", path);
        let sid = &self.lease.token.capability;
        [sid[3], sid[4], sid[5], sid[6]]
    }
}

/// Kept by the task's Job Object until the entire tree has ended.
pub struct Lease {
    token: Token,
    _grants: Grants,
}

impl std::fmt::Debug for Lease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lease").finish_non_exhaustive()
    }
}

pub(crate) fn wrap_available(
    policy: &SandboxPolicy,
    bridge: Option<&NetBridge>,
    mut command: Command,
) -> Result<WindowsCommand, WrapError> {
    apply_env(&mut command, policy, bridge)?;
    prepare(policy, command)
        .map(|cmd| WindowsCommand::Restricted(Box::new(cmd)))
        .map_err(|err| WrapError::Setup(err.to_string()))
}

fn prepare(policy: &SandboxPolicy, command: Command) -> io::Result<RestrictedCommand> {
    let token = Token::new()?;
    let grants = Grants::apply(policy, &token)?;
    Ok(RestrictedCommand {
        command,
        lease: Lease {
            token,
            _grants: grants,
        },
    })
}

/// Adapted from Codex env.rs::apply_no_network_to_env. No denybin scripts
/// in the user's home, and no inherited proxy/no-proxy exception wins.
fn apply_env(
    cmd: &mut Command,
    policy: &SandboxPolicy,
    bridge: Option<&NetBridge>,
) -> Result<(), WrapError> {
    let tmp = process::command_path(&policy.tmp_dir);
    for key in ["TMPDIR", "TMP", "TEMP"] {
        cmd.env(key, tmp);
    }
    let port = match &policy.network {
        NetworkPolicy::Full => return Ok(()),
        NetworkPolicy::Allowlist(_) => bridge.ok_or(WrapError::ProxyMissing)?.port,
        NetworkPolicy::Blocked => {
            cmd.env("SBX_NONET_ACTIVE", "1")
                .env("PIP_NO_INDEX", "1")
                .env("PIP_DISABLE_PIP_VERSION_CHECK", "1")
                .env("NPM_CONFIG_OFFLINE", "true")
                .env("CARGO_NET_OFFLINE", "true")
                .env("GIT_SSH_COMMAND", "cmd /d /c exit 1")
                .env("GIT_ALLOW_PROTOCOL", "file");
            9
        }
    };
    let url = format!("http://127.0.0.1:{port}");
    for name in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "GIT_HTTP_PROXY",
        "GIT_HTTPS_PROXY",
    ] {
        cmd.env(name, &url);
    }
    cmd.env("NO_PROXY", "");
    Ok(())
}

pub(crate) fn probe() -> OsSandboxStatus {
    match probe_run() {
        Ok(()) => OsSandboxStatus::Partial {
            reason: t!("common-sandbox-windows-partial"),
        },
        Err(err) => OsSandboxStatus::unavailable(t!(
            "common-sandbox-windows-failed",
            error = err.to_string()
        )),
    }
}

fn test_job() -> io::Result<OwnedHandle> {
    // SAFETY: fresh unnamed job used only by the probe and live tests. The
    // real runner uses exec's job, with its memory cap and kill-on-close.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    OwnedHandle::try_from(unsafe { HandleOrNull::from_raw_handle(job) })
        .map_err(|_| io::Error::last_os_error())
}

fn probe_run() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let base = dir.path().canonicalize()?;
    let root = base.join("work");
    std::fs::create_dir(&root)?;
    let secret = root.join("hidden");
    std::fs::write(&secret, "secret")?;
    let policy = SandboxPolicy {
        mode: SandboxMode::Strict,
        writable_roots: vec![root.clone()],
        denied_read: vec![secret],
        ..SandboxPolicy::off(root.clone(), root.clone())
    };
    let mut cmd = Command::new(process::system_cmd()?);
    cmd.current_dir(&root).args([
        "/d",
        "/c",
        "(echo ok>inside) & (echo no>..\\outside) & (type hidden >leak) & exit /b 0",
    ]);
    let job = test_job()?;
    let mut child = prepare(&policy, cmd)?.spawn(&job, false)?;
    drop(child.stdin.take());
    let status = child.process.wait(10000)?;
    if !status.success()
        || !root.join("inside").try_exists()?
        || base.join("outside").try_exists()?
        || std::fs::metadata(root.join("leak"))?.len() != 0
    {
        return Err(io::Error::other(format!(
            "restricted cmd.exe filesystem check ({status})"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod windows_tests;
