//! Out-of-band subscription quota reader for Antigravity (`agy usage --json`).

use std::process::Stdio;
use std::time::Duration;

use chrono::DateTime;
use serde_json::Value;
use tokio::io::AsyncReadExt;

use crate::antigravity::args::cli_prefix_args;
use crate::antigravity::{AntigravityConfig, LOGIN_HINT};
use crate::env::{AGY_STRIP_ENV, AGY_STRIP_PREFIXES};
use crate::process::spawn_tree;
use crate::{RateWindow, TransportError, launcher};

const USAGE_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_USAGE_BYTES: u64 = 256 * 1024;
const MAX_STDERR_BYTES: u64 = 8 * 1024;

/// Builds the argv for `usage --json`, keeping any wrapper prefix before `"acp"`.
pub(crate) fn usage_args(base_args: &[String]) -> Vec<String> {
    let mut args = cli_prefix_args(base_args).to_vec();
    args.push("usage".to_string());
    args.push("--json".to_string());
    args
}

/// Runs `agy usage --json` and parses its quota groups into [`RateWindow`]s.
/// Returns `Ok(None)` when the CLI binary is not installed.
pub(crate) async fn fetch_usage(
    config: &AntigravityConfig,
) -> Result<Option<Vec<RateWindow>>, TransportError> {
    let args = usage_args(&config.args);
    let mut cmd = launcher::command_with_prefixes(
        &config.command,
        AGY_STRIP_ENV,
        AGY_STRIP_PREFIXES,
        &[("NO_COLOR", "1")],
        &config.extra_env,
    );
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let (mut child, tree) = match spawn_tree(&mut cmd) {
        Ok(spawned) => spawned,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(TransportError::Spawn {
                command: config.command.display().to_string(),
                source: err,
            });
        }
    };
    struct TreeGuard {
        tree: crate::process::ProcessTree,
        active: bool,
    }
    impl Drop for TreeGuard {
        fn drop(&mut self) {
            if self.active {
                self.tree.kill();
            }
        }
    }
    let mut tree_guard = TreeGuard { tree, active: true };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let wait_res = tokio::time::timeout(USAGE_TIMEOUT, async {
        let mut stdout_buf = Vec::new();
        let mut stderr_buf = Vec::new();
        let read_out = async {
            if let Some(stdout) = stdout_pipe {
                let _ = stdout
                    .take(MAX_USAGE_BYTES)
                    .read_to_end(&mut stdout_buf)
                    .await;
            }
        };
        let read_err = async {
            if let Some(stderr) = stderr_pipe {
                let _ = stderr
                    .take(MAX_STDERR_BYTES)
                    .read_to_end(&mut stderr_buf)
                    .await;
            }
        };
        tokio::join!(read_out, read_err);
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((status, stdout_buf, stderr_buf))
    })
    .await;

    let (status, stdout_bytes, stderr_bytes) = match wait_res {
        Ok(Ok(out)) => {
            tree_guard.active = false;
            out
        }
        Ok(Err(err)) => {
            tree_guard.tree.kill();
            tree_guard.active = false;
            return Err(TransportError::Protocol(format!(
                "{} usage --json failed: {err}",
                config.command.display()
            )));
        }
        Err(_) => {
            tree_guard.tree.kill();
            tree_guard.active = false;
            let _ = child.start_kill();
            return Err(TransportError::Protocol(format!(
                "{} usage --json timed out",
                config.command.display()
            )));
        }
    };

    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let detail = stderr.trim();
        let stderr_tail: String = detail.chars().take(2048).collect();
        return Err(TransportError::Exited {
            command: format!("{} usage --json", config.command.display()),
            status: status.to_string(),
            stderr_tail,
        });
    }

    let windows = parse_usage_json(&stdout_bytes)?;
    Ok((!windows.is_empty()).then_some(windows))
}

/// Parses `agy usage --json` stdout into ordered [`RateWindow`] entries.
pub(crate) fn parse_usage_json(bytes: &[u8]) -> Result<Vec<RateWindow>, TransportError> {
    let body: Value = serde_json::from_slice(bytes)
        .map_err(|err| TransportError::Protocol(format!("invalid agy usage JSON: {err}")))?;

    if let Some(status) = body.get("status").and_then(Value::as_str) {
        let lower = status.trim().to_ascii_lowercase();
        match lower.as_str() {
            "ok" | "success" => {}
            "unauthenticated" | "not_signed_in" | "auth_required" => {
                return Err(TransportError::NotSignedIn(format!(
                    "agy usage status={status} (run `{LOGIN_HINT}` to sign in)"
                )));
            }
            _ => {
                let detail = body
                    .get("error")
                    .or_else(|| body.get("message"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let msg = match detail {
                    Some(err_msg) => format!("agy usage status={status}: {err_msg}"),
                    None => format!("agy usage status={status}"),
                };
                return Err(TransportError::Remote(msg));
            }
        }
    }

    let groups = body
        .pointer("/command/data/groups")
        .or_else(|| body.get("groups"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();

    let multi_group = groups.len() > 1;
    let mut windows = Vec::new();
    for group in groups {
        let group_name = group
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        let mut parsed: Vec<(u8, RateWindow)> = Vec::new();
        for bucket in buckets {
            // `agy >= 1.5.28` omits `remaining_fraction` when a bucket has no data.
            let Some(remaining) = bucket
                .get("remaining_fraction")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
            else {
                continue;
            };
            let bucket_id = bucket.get("id").and_then(Value::as_str).unwrap_or_default();
            let raw_window = bucket
                .get("window")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let span = normalize_span(raw_window, bucket_id);
            let rank = span_rank(&span);
            let id = if multi_group {
                let qualifier = group_qualifier(group_name, bucket_id);
                if qualifier.is_empty() {
                    span
                } else {
                    format!("{span}_{qualifier}")
                }
            } else {
                span
            };
            let resets_at = bucket.get("reset_time").and_then(parse_reset_time);
            parsed.push((
                rank,
                RateWindow {
                    id,
                    utilization: (1.0 - remaining).clamp(0.0, 1.0),
                    resets_at,
                },
            ));
        }
        parsed.sort_by_key(|(rank, _)| *rank);
        windows.extend(parsed.into_iter().map(|(_, w)| w));
    }

    Ok(windows)
}

fn normalize_span(raw_window: &str, bucket_id: &str) -> String {
    let win = raw_window.trim().to_ascii_lowercase();
    let candidate = if !win.is_empty() {
        win.as_str()
    } else {
        bucket_id
            .rsplit_once('-')
            .map_or(bucket_id, |(_, tail)| tail)
    };
    match candidate {
        "5h" | "five_hour" | "five-hour" => "five_hour".to_string(),
        "weekly" | "7d" | "seven_day" | "seven-day" => "seven_day".to_string(),
        "daily" | "1d" | "24h" | "one_day" | "one-day" => "daily".to_string(),
        other => other.trim().to_ascii_lowercase(),
    }
}

fn span_rank(span: &str) -> u8 {
    match span {
        "five_hour" => 0,
        "daily" => 1,
        "seven_day" => 2,
        _ => 3,
    }
}

fn group_qualifier(group_name: &str, bucket_id: &str) -> String {
    let id_lower = bucket_id.trim().to_ascii_lowercase();
    let name_lower = group_name.trim().to_ascii_lowercase();
    if id_lower.starts_with("gemini-") || name_lower.contains("gemini") {
        "gemini".to_string()
    } else if id_lower.starts_with("3p-")
        || (name_lower.contains("claude") && name_lower.contains("gpt"))
    {
        "claude/gpt".to_string()
    } else if name_lower.contains("claude") {
        "claude".to_string()
    } else if let Some((prefix, _)) = id_lower.split_once('-')
        && !prefix.is_empty()
    {
        prefix.to_string()
    } else {
        name_lower
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string()
    }
}

fn parse_reset_time(value: &Value) -> Option<i64> {
    match value {
        Value::String(text) => DateTime::parse_from_rfc3339(text.trim())
            .ok()
            .map(|dt| dt.timestamp())
            .filter(|&ts| ts > 0),
        Value::Number(num) => {
            let raw = num.as_f64()?;
            if !raw.is_finite() || raw <= 0.0 {
                return None;
            }
            let secs = if raw > 1e11 { raw / 1000.0 } else { raw } as i64;
            (secs > 0).then_some(secs)
        }
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
    }
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod usage_tests;
