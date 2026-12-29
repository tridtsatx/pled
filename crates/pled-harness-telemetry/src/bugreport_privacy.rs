//! Privacy scrubber and mandatory pre-send verifier for anonymous bug reports and feedback.
//!
//! Every outbound `BugReport` and `FeedbackReport` must pass [`verify_bug_report`] or
//! [`verify_feedback`] before leaving the process. Violations report only a category label —
//! never the matched secret, path, or session snippet.

use std::borrow::Cow;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_telemetry_wire::{
    BugReport, FeedbackReport, MAX_BUG_REPORT_BYTES, MAX_FEEDBACK_BYTES, MAX_LOG_LINE_BYTES,
    MAX_LOG_LINES,
};
use pled_harness_types::SecretSet;

use crate::privacy_scan::{
    collapse_secret_labels, contains_email, contains_non_loopback_ip, contains_user_path,
    detect_secret_pattern, scrub_patterns,
};

/// Only the tail of each log file is read so memory stays bounded.
const LOG_TAIL_BYTES: u64 = 64 * 1024;
const MIN_DIAG_PATH_LEN: usize = 4;
const MIN_BODY_PATH_LEN: usize = 8;

/// Local values used strictly for scrubbing and negative leak checks; never serialized or sent.
#[derive(Clone, Debug, Default)]
pub struct AuditContext {
    pub secrets: Arc<SecretSet>,
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub home_dir: Option<String>,
    pub username: Option<String>,
    pub hostname: Option<String>,
    pub custom_names: Vec<String>,
    pub session_paths: Vec<String>,
    pub session_excerpts_strict: Vec<String>,
    pub session_excerpts_body: Vec<String>,
}

/// Reason a report was blocked from leaving the machine. Never echoes sensitive values.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PrivacyViolation {
    #[error("report failed schema validation: {0}")]
    Schema(String),
    #[error("secret detected: {0}")]
    SecretDetected(&'static str),
    #[error("active session id leaked into report")]
    SessionIdLeak,
    #[error("path leaked into report: {0}")]
    PathLeak(&'static str),
    #[error("personal identifier leaked into report: {0}")]
    PiiLeak(&'static str),
    #[error("session content leaked into {0}")]
    SessionContentLeak(&'static str),
}

/// Summary returned after a report passes privacy verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivacyReport {
    pub checked_bytes: u32,
    pub scrubbed_log_lines: u32,
    pub dropped_log_lines: u32,
    pub diagnostics_included: bool,
}

/// Reads the last 64 KiB of each log file, keeps only `WARN`/`ERROR` lines from
/// `pled_harness*` targets, scrubs secrets/paths/PII/session identifiers, and drops any line
/// that still contains session paths or excerpts.
pub fn scrub_log_files(log_paths: &[PathBuf], ctx: &AuditContext) -> (Vec<String>, u32) {
    let mut kept = Vec::new();
    let mut dropped: u32 = 0;
    for path in log_paths {
        let Some(tail) = read_tail(path, LOG_TAIL_BYTES) else {
            continue;
        };
        for raw_line in tail.lines() {
            let line = raw_line.trim_end();
            if !is_pled_warn_or_error(line) {
                continue;
            }
            let scrubbed = scrub_line(line, ctx);
            if line_leaks_session(&scrubbed, ctx) {
                dropped = dropped.saturating_add(1);
                continue;
            }
            kept.push(truncate_utf8(&scrubbed, MAX_LOG_LINE_BYTES));
        }
    }
    if kept.len() > MAX_LOG_LINES {
        let excess = kept.len() - MAX_LOG_LINES;
        kept.drain(..excess);
    }
    (kept, dropped)
}

fn read_tail(path: &PathBuf, max_bytes: u64) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let skip_first = len > max_bytes;
    if skip_first {
        file.seek(SeekFrom::End(-(max_bytes as i64))).ok()?;
    }
    let mut buf = Vec::with_capacity(len.min(max_bytes) as usize);
    file.take(max_bytes).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    if skip_first {
        text.split_once('\n').map(|(_, rest)| rest.to_owned())
    } else {
        Some(text)
    }
}

/// Matches lines emitted by `pled_harness_config::logging::FileLogger`:
/// `2026-12-25T12:34:56.789Z WARN  pled_harness_core: ...`.
fn is_pled_warn_or_error(line: &str) -> bool {
    let mut parts = line.split_whitespace();
    let (Some(ts), Some(level), Some(target)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    ts.len() >= 20
        && ts.as_bytes().first().is_some_and(u8::is_ascii_digit)
        && ts.ends_with('Z')
        && matches!(level, "WARN" | "ERROR")
        && target.starts_with("pled_harness")
}

fn scrub_line(line: &str, ctx: &AuditContext) -> String {
    let mut s = match ctx.secrets.redact(line) {
        Cow::Borrowed(_) => line.to_owned(),
        Cow::Owned(redacted) => collapse_secret_labels(&redacted),
    };
    if let Some(sid) = ctx.session_id.as_deref().filter(|v| v.len() >= 4) {
        s = s.replace(sid, "<session>");
    }
    if let Some(cwd) = ctx.cwd.as_deref().filter(|v| v.len() >= 4) {
        s = s.replace(cwd, "<cwd>");
    }
    if let Some(home) = ctx.home_dir.as_deref().filter(|v| v.len() >= 4) {
        s = s.replace(home, "~");
    }
    if let Some(host) = ctx.hostname.as_deref().filter(|v| v.len() >= 4) {
        s = s.replace(host, "<host>");
    }
    if let Some(user) = ctx.username.as_deref().filter(|v| v.len() >= 5) {
        s = replace_word_boundary(&s, user, "<user>");
    }
    for custom in &ctx.custom_names {
        if custom.len() >= 3 {
            s = s.replace(custom.as_str(), "<custom>");
        }
    }
    scrub_patterns(&s)
}

fn replace_word_boundary(input: &str, needle: &str, replacement: &str) -> String {
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut from = 0;
    while let Some(rel) = input[from..].find(needle) {
        let start = from + rel;
        let end = start + needle.len();
        let left_ok = start == 0 || !is_word(bytes[start - 1]);
        let right_ok = end == bytes.len() || !is_word(bytes[end]);
        out.push_str(&input[from..start]);
        if left_ok && right_ok {
            out.push_str(replacement);
        } else {
            out.push_str(needle);
        }
        from = end;
    }
    out.push_str(&input[from..]);
    out
}

fn line_leaks_session(line: &str, ctx: &AuditContext) -> bool {
    if ctx
        .session_paths
        .iter()
        .any(|p| p.len() >= MIN_DIAG_PATH_LEN && line.contains(p.as_str()))
    {
        return true;
    }
    ctx.session_excerpts_strict
        .iter()
        .any(|chunk| chunk.len() >= 20 && line.contains(chunk.as_str()))
}

fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let end = (0..=max_bytes)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    text[..end].to_owned()
}

/// Mandatory pre-send privacy check for [`BugReport`].
pub fn verify_bug_report(
    report: &BugReport,
    ctx: &AuditContext,
) -> Result<PrivacyReport, PrivacyViolation> {
    verify_bug_report_with_counts(report, ctx, 0)
}

/// Variant preserving `dropped_log_lines` collected by [`scrub_log_files`].
pub fn verify_bug_report_with_counts(
    report: &BugReport,
    ctx: &AuditContext,
    dropped_log_lines: u32,
) -> Result<PrivacyReport, PrivacyViolation> {
    verify_bug_report_inner(report, ctx, dropped_log_lines, false)
}

/// Preview variant: runs every privacy and leak check while allowing draft empty title/description.
pub fn verify_bug_report_preview(
    report: &BugReport,
    ctx: &AuditContext,
    dropped_log_lines: u32,
) -> Result<PrivacyReport, PrivacyViolation> {
    verify_bug_report_inner(report, ctx, dropped_log_lines, true)
}

fn verify_bug_report_inner(
    report: &BugReport,
    ctx: &AuditContext,
    dropped_log_lines: u32,
    preview: bool,
) -> Result<PrivacyReport, PrivacyViolation> {
    let schema = if preview {
        report.check_preview()
    } else {
        report.check()
    };
    schema.map_err(PrivacyViolation::Schema)?;
    let bytes = serde_json::to_vec(report).map_err(|e| PrivacyViolation::Schema(e.to_string()))?;
    if bytes.len() > MAX_BUG_REPORT_BYTES {
        return Err(PrivacyViolation::Schema(format!(
            "serialized bug report exceeds {MAX_BUG_REPORT_BYTES} bytes"
        )));
    }
    let json = String::from_utf8_lossy(&bytes);
    check_global_leaks(&json, ctx)?;

    let mut scrubbed_log_lines = 0u32;
    if let Some(diag) = &report.diagnostics {
        scrubbed_log_lines = u32::try_from(diag.logs.len()).unwrap_or(u32::MAX);
        let diag_json =
            serde_json::to_string(diag).map_err(|e| PrivacyViolation::Schema(e.to_string()))?;
        check_diagnostics_leaks(&diag_json, ctx)?;
    }
    let body = format!("{}\n{}", report.title, report.description);
    check_body_leaks(&body, ctx)?;

    Ok(PrivacyReport {
        checked_bytes: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        scrubbed_log_lines,
        dropped_log_lines,
        diagnostics_included: report.diagnostics.is_some(),
    })
}

/// Mandatory pre-send privacy check for [`FeedbackReport`].
pub fn verify_feedback(
    report: &FeedbackReport,
    ctx: &AuditContext,
) -> Result<PrivacyReport, PrivacyViolation> {
    report.check().map_err(PrivacyViolation::Schema)?;
    let bytes = serde_json::to_vec(report).map_err(|e| PrivacyViolation::Schema(e.to_string()))?;
    if bytes.len() > MAX_FEEDBACK_BYTES {
        return Err(PrivacyViolation::Schema(format!(
            "serialized feedback exceeds {MAX_FEEDBACK_BYTES} bytes"
        )));
    }
    let json = String::from_utf8_lossy(&bytes);
    check_global_leaks(&json, ctx)?;
    check_body_leaks(&report.message, ctx)?;

    Ok(PrivacyReport {
        checked_bytes: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        scrubbed_log_lines: 0,
        dropped_log_lines: 0,
        diagnostics_included: false,
    })
}

fn check_global_leaks(json: &str, ctx: &AuditContext) -> Result<(), PrivacyViolation> {
    if matches!(ctx.secrets.redact(json), Cow::Owned(_)) {
        return Err(PrivacyViolation::SecretDetected("known daemon secret"));
    }
    if let Some(kind) = detect_secret_pattern(json) {
        return Err(PrivacyViolation::SecretDetected(kind));
    }
    if let Some(sid) = ctx.session_id.as_deref().filter(|v| v.len() >= 4)
        && json.contains(sid)
    {
        return Err(PrivacyViolation::SessionIdLeak);
    }
    let unescaped = json.replace("\\\\", "\\");
    if let Some(cwd) = ctx.cwd.as_deref().filter(|v| v.len() >= 4)
        && (json.contains(cwd) || unescaped.contains(cwd))
    {
        return Err(PrivacyViolation::PathLeak("working directory"));
    }
    if let Some(home) = ctx.home_dir.as_deref().filter(|v| v.len() >= 4)
        && (json.contains(home) || unescaped.contains(home))
    {
        return Err(PrivacyViolation::PathLeak("home directory"));
    }
    Ok(())
}

fn check_diagnostics_leaks(diag_json: &str, ctx: &AuditContext) -> Result<(), PrivacyViolation> {
    if contains_user_path(diag_json) {
        return Err(PrivacyViolation::PathLeak("absolute filesystem path"));
    }
    if contains_email(diag_json) {
        return Err(PrivacyViolation::PiiLeak("email address"));
    }
    if contains_non_loopback_ip(diag_json) {
        return Err(PrivacyViolation::PiiLeak("IP address"));
    }
    if let Some(host) = ctx
        .hostname
        .as_deref()
        .filter(|v| v.len() >= 4 && !v.eq_ignore_ascii_case("localhost"))
        && diag_json.contains(host)
    {
        return Err(PrivacyViolation::PiiLeak("hostname"));
    }
    let unescaped = diag_json.replace("\\\\", "\\");
    if ctx.session_paths.iter().any(|p| {
        p.len() >= MIN_DIAG_PATH_LEN
            && (diag_json.contains(p.as_str()) || unescaped.contains(p.as_str()))
    }) {
        return Err(PrivacyViolation::PathLeak("session file path"));
    }
    if ctx
        .session_excerpts_strict
        .iter()
        .any(|chunk| chunk.len() >= 20 && diag_json.contains(chunk.as_str()))
    {
        return Err(PrivacyViolation::SessionContentLeak("diagnostics/logs"));
    }
    Ok(())
}

fn check_body_leaks(body: &str, ctx: &AuditContext) -> Result<(), PrivacyViolation> {
    if contains_user_path(body) {
        return Err(PrivacyViolation::PathLeak("absolute filesystem path"));
    }
    if contains_email(body) {
        return Err(PrivacyViolation::PiiLeak("email address"));
    }
    let normalized = body.replace('\\', "/");
    if ctx.session_paths.iter().any(|p| {
        let p_norm = p.replace('\\', "/");
        p_norm.len() >= MIN_BODY_PATH_LEN
            && p_norm.contains('/')
            && (body.contains(p.as_str()) || normalized.contains(&p_norm))
    }) {
        return Err(PrivacyViolation::PathLeak("session file path"));
    }
    if ctx
        .session_excerpts_body
        .iter()
        .any(|chunk| chunk.len() >= 48 && body.contains(chunk.as_str()))
    {
        return Err(PrivacyViolation::SessionContentLeak("report text"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "bugreport_privacy_tests.rs"]
mod bugreport_privacy_tests;
