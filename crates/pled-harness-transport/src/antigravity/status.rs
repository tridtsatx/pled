//! Availability and auth-status probe (`--version`, plus `login --status` on `agy >= 1.5.28`).

use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::TransportStatus;
use crate::antigravity::args::{AgyVersion, cli_prefix_args};
use crate::antigravity::{AntigravityConfig, LOGIN_HINT};
use crate::env::{AGY_STRIP_ENV, AGY_STRIP_PREFIXES};
use crate::launcher;
use crate::process::spawn_tree;

const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_VERSION_BYTES: usize = 4096;

/// Probe whether `agy` is installed, parse its [`AgyVersion`], and check auth status
/// via `agy login --status` when supported (`>= 1.5.28`). Never starts ACP or spends a request.
pub(crate) async fn probe_status(
    config: &AntigravityConfig,
) -> (TransportStatus, Option<AgyVersion>) {
    let prefix = cli_prefix_args(&config.args);
    let mut version_args = prefix.to_vec();
    version_args.push("--version".to_string());

    let mut cmd = launcher::command_with_prefixes(
        &config.command,
        AGY_STRIP_ENV,
        AGY_STRIP_PREFIXES,
        &[("NO_COLOR", "1")],
        &config.extra_env,
    );
    cmd.args(&version_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let (mut child, tree) = match spawn_tree(&mut cmd) {
        Ok(spawned) => spawned,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return (
                TransportStatus {
                    installed: false,
                    version: None,
                    signed_in: None,
                    detail: format!("{} not found in PATH", config.command.display()),
                    login_hint: LOGIN_HINT.to_string(),
                },
                None,
            );
        }
        Err(err) => {
            return (
                TransportStatus {
                    installed: false,
                    version: None,
                    signed_in: None,
                    detail: format!("failed to run {}: {err}", config.command.display()),
                    login_hint: LOGIN_HINT.to_string(),
                },
                None,
            );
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
            let parsed = version.as_deref().and_then(AgyVersion::parse);
            let (signed_in, detail) = match (&version, parsed) {
                (Some(ver), Some(parsed_ver)) if parsed_ver.supports_login_status() => {
                    probe_login_status(config, prefix, ver).await
                }
                (Some(ver), _) => (None, format!("Antigravity {ver}")),
                (None, _) => (None, "Antigravity (installed)".to_string()),
            };
            (
                TransportStatus {
                    installed: true,
                    version,
                    signed_in,
                    detail,
                    login_hint: LOGIN_HINT.to_string(),
                },
                parsed,
            )
        }
        Ok(Ok((status, _))) => (
            TransportStatus {
                installed: true,
                version: None,
                signed_in: None,
                detail: format!("{} --version exited ({status})", config.command.display()),
                login_hint: LOGIN_HINT.to_string(),
            },
            None,
        ),
        Ok(Err(err)) => (
            TransportStatus {
                installed: true,
                version: None,
                signed_in: None,
                detail: format!("{} --version failed: {err}", config.command.display()),
                login_hint: LOGIN_HINT.to_string(),
            },
            None,
        ),
        Err(_) => {
            // `wait` did not finish, so the child is unreaped: its tree is still ours to kill.
            tree.kill();
            let _ = child.start_kill();
            (
                TransportStatus {
                    installed: true,
                    version: None,
                    signed_in: None,
                    detail: format!("{} --version timed out", config.command.display()),
                    login_hint: LOGIN_HINT.to_string(),
                },
                None,
            )
        }
    }
}

async fn probe_login_status(
    config: &AntigravityConfig,
    prefix: &[String],
    version: &str,
) -> (Option<bool>, String) {
    let mut args = prefix.to_vec();
    args.push("login".to_string());
    args.push("--status".to_string());

    let mut cmd = launcher::command_with_prefixes(
        &config.command,
        AGY_STRIP_ENV,
        AGY_STRIP_PREFIXES,
        &[("NO_COLOR", "1")],
        &config.extra_env,
    );
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let Ok((mut child, tree)) = spawn_tree(&mut cmd) else {
        return (None, format!("Antigravity {version} · via agy CLI"));
    };
    match tokio::time::timeout(STATUS_TIMEOUT, child.wait()).await {
        Ok(Ok(status)) => match status.code() {
            Some(0) => (Some(true), format!("Antigravity {version} · signed in")),
            Some(1) => (
                Some(false),
                format!("Antigravity {version} · not signed in"),
            ),
            _ => (None, format!("Antigravity {version} · via agy CLI")),
        },
        Ok(Err(_)) => (None, format!("Antigravity {version} · via agy CLI")),
        Err(_) => {
            tree.kill();
            let _ = child.start_kill();
            (None, format!("Antigravity {version} · via agy CLI"))
        }
    }
}
