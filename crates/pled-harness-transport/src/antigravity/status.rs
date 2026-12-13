//! Availability probe (`<command> --version` with timeout) for Antigravity.

use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::TransportStatus;
use crate::antigravity::{AntigravityConfig, LOGIN_HINT};
use crate::env::AGY_STRIP_ENV;
use crate::launcher;
use crate::process::spawn_tree;

const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_VERSION_BYTES: usize = 4096;

/// Probe whether `agy` is installed and read its version without starting ACP
/// or spending a model request.
pub(crate) async fn probe_status(config: &AntigravityConfig) -> TransportStatus {
    let mut cmd = launcher::command(&config.command, AGY_STRIP_ENV, &[], &config.extra_env);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let (mut child, tree) = match spawn_tree(&mut cmd) {
        Ok(spawned) => spawned,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return TransportStatus {
                installed: false,
                version: None,
                signed_in: None,
                detail: format!("{} not found in PATH", config.command.display()),
                login_hint: LOGIN_HINT.to_string(),
            };
        }
        Err(err) => {
            return TransportStatus {
                installed: false,
                version: None,
                signed_in: None,
                detail: format!("failed to run {}: {err}", config.command.display()),
                login_hint: LOGIN_HINT.to_string(),
            };
        }
    };

    let stdout_pipe = child.stdout.take();
    let wait_res = tokio::time::timeout(STATUS_TIMEOUT, async {
        let mut buf = Vec::new();
        if let Some(stdout) = stdout_pipe {
            let mut capped = stdout.take(MAX_VERSION_BYTES as u64);
            let _ = capped.read_to_end(&mut buf).await;
        }
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((status, buf))
    })
    .await;

    match wait_res {
        Ok(Ok((status, stdout_bytes))) if status.success() => {
            let raw = String::from_utf8_lossy(&stdout_bytes);
            let version = raw
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(|line| line.strip_prefix("agy ").unwrap_or(line).trim().to_string());
            let detail = match &version {
                Some(ver) => format!("Antigravity {ver}"),
                None => "Antigravity (installed)".to_string(),
            };
            // `initialize` authMethods does not report sign-in state and
            // spawning `agy acp` takes several seconds; report `None`.
            TransportStatus {
                installed: true,
                version,
                signed_in: None,
                detail,
                login_hint: LOGIN_HINT.to_string(),
            }
        }
        Ok(Ok((status, _))) => TransportStatus {
            installed: true,
            version: None,
            signed_in: None,
            detail: format!("{} --version exited ({status})", config.command.display()),
            login_hint: LOGIN_HINT.to_string(),
        },
        Ok(Err(err)) => TransportStatus {
            installed: true,
            version: None,
            signed_in: None,
            detail: format!("{} --version failed: {err}", config.command.display()),
            login_hint: LOGIN_HINT.to_string(),
        },
        Err(_) => {
            // `wait` did not finish, so the child is unreaped: its tree is still ours to kill.
            tree.kill();
            let _ = child.start_kill();
            TransportStatus {
                installed: true,
                version: None,
                signed_in: None,
                detail: format!("{} --version timed out", config.command.display()),
                login_hint: LOGIN_HINT.to_string(),
            }
        }
    }
}
