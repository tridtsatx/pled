//! Cheap CLI installation and sign-in status probe (`--version`, `auth status`).
//!
//! Never makes a model request; bounds both wall time and captured stdout.

use std::io::ErrorKind;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use serde::Deserialize;
use tokio::io::AsyncReadExt;

use crate::TransportStatus;
use crate::env::CLAUDE_STRIP_ENV;
use crate::launcher;
use crate::process::spawn_tree;

pub(crate) const LOGIN_HINT: &str = "claude auth login";

/// Short wall-clock cap per probe subprocess so status checks never stall UI.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Cap stdout captured from `--version` / `auth status` (64 KiB).
const MAX_PROBE_OUTPUT_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthStatusJson {
    #[serde(default)]
    logged_in: Option<bool>,
    #[serde(default)]
    auth_method: Option<String>,
}

enum ProbeOutcome {
    NotFound,
    SpawnFailed(String),
    TimedOut,
    Completed { status: ExitStatus, stdout: String },
}

pub(crate) async fn probe_status(
    command: &Path,
    extra_env: &[(String, String)],
) -> TransportStatus {
    let version = match run_probe(command, &["--version"], extra_env).await {
        ProbeOutcome::NotFound => {
            return TransportStatus {
                installed: false,
                version: None,
                signed_in: None,
                detail: "Claude Code CLI not found".to_string(),
                login_hint: LOGIN_HINT.to_string(),
            };
        }
        ProbeOutcome::SpawnFailed(err) => {
            return TransportStatus {
                installed: false,
                version: None,
                signed_in: None,
                detail: format!("failed to run Claude Code CLI: {err}"),
                login_hint: LOGIN_HINT.to_string(),
            };
        }
        ProbeOutcome::TimedOut => {
            return TransportStatus {
                installed: true,
                version: None,
                signed_in: None,
                detail: "Claude Code (version check timed out)".to_string(),
                login_hint: LOGIN_HINT.to_string(),
            };
        }
        ProbeOutcome::Completed { status, stdout } => {
            if status.success() {
                parse_version(&stdout)
            } else {
                None
            }
        }
    };

    let (signed_in, auth_method) = match run_probe(command, &["auth", "status"], extra_env).await {
        ProbeOutcome::Completed { status, stdout } => parse_auth_status(&stdout, status),
        ProbeOutcome::TimedOut => (None, None),
        ProbeOutcome::NotFound | ProbeOutcome::SpawnFailed(_) => (None, None),
    };

    let detail = format_detail(version.as_deref(), signed_in, auth_method.as_deref());
    TransportStatus {
        installed: true,
        version,
        signed_in,
        detail,
        login_hint: LOGIN_HINT.to_string(),
    }
}

async fn run_probe(command: &Path, args: &[&str], extra_env: &[(String, String)]) -> ProbeOutcome {
    let mut cmd = launcher::command(command, CLAUDE_STRIP_ENV, &[], extra_env);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    // A tree, not just the child: behind a `.cmd` shim the child is `cmd.exe`, and killing it
    // alone would leave node running.
    let (mut child, tree) = match spawn_tree(&mut cmd) {
        Ok(spawned) => spawned,
        Err(err) if err.kind() == ErrorKind::NotFound => return ProbeOutcome::NotFound,
        Err(err) => return ProbeOutcome::SpawnFailed(err.to_string()),
    };

    let Some(mut stdout) = child.stdout.take() else {
        return ProbeOutcome::SpawnFailed("child stdout pipe unavailable".to_string());
    };

    let work = async {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match stdout.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => {
                    let remaining = MAX_PROBE_OUTPUT_BYTES.saturating_sub(buf.len());
                    if remaining > 0 {
                        buf.extend_from_slice(&chunk[..n.min(remaining)]);
                    }
                }
                Err(_) => break,
            }
        }
        let status = child.wait().await;
        (status, String::from_utf8_lossy(&buf).into_owned())
    };

    match tokio::time::timeout(PROBE_TIMEOUT, work).await {
        Ok((Ok(status), stdout)) => ProbeOutcome::Completed { status, stdout },
        Ok((Err(err), _)) => ProbeOutcome::SpawnFailed(err.to_string()),
        Err(_) => {
            // `wait` did not finish, so the child is unreaped: its tree is still ours to kill.
            tree.kill();
            let _ = child.kill().await;
            let _ = child.wait().await;
            ProbeOutcome::TimedOut
        }
    }
}

/// Parse `claude --version` output such as `"2.1.326 (Claude Code)\n"` into `"2.1.326"`.
pub(crate) fn parse_version(raw: &str) -> Option<String> {
    let line = raw.lines().find(|l| !l.trim().is_empty())?.trim();
    let token = line.split_whitespace().next()?;
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

/// Parse `claude auth status` JSON output and exit status.
///
/// Per Claude Code CLI reference: prints JSON with `authMethod` (`none`,
/// `claude.ai`, `oauth_token`, `api_key`, `api_key_helper`, `third_party`) and
/// optional `loggedIn`; exits 0 if logged in, 1 if not.
pub(crate) fn parse_auth_status(
    stdout: &str,
    status: ExitStatus,
) -> (Option<bool>, Option<String>) {
    if let Ok(parsed) = serde_json::from_str::<AuthStatusJson>(stdout.trim()) {
        let method = parsed.auth_method.filter(|m| !m.is_empty() && m != "none");
        let signed_in = match parsed.logged_in {
            Some(v) => Some(v),
            None => match method.as_deref() {
                Some(_) => Some(true),
                None if status.success() => Some(true),
                None if status.code() == Some(1) => Some(false),
                None => None,
            },
        };
        return (signed_in, method);
    }

    if status.success() {
        (Some(true), None)
    } else if status.code() == Some(1) {
        (Some(false), None)
    } else {
        (None, None)
    }
}

fn format_detail(
    version: Option<&str>,
    signed_in: Option<bool>,
    auth_method: Option<&str>,
) -> String {
    let base = match version {
        Some(v) => format!("Claude Code {v}"),
        None => "Claude Code".to_string(),
    };
    match signed_in {
        Some(true) => match auth_method {
            Some(method) => format!("{base} · {method}"),
            None => format!("{base} · signed in"),
        },
        Some(false) => format!("{base} · not signed in"),
        None => base,
    }
}
