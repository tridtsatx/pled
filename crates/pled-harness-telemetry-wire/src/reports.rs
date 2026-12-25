//! Anonymous bug-report and feedback wire schemas shared by Pled Harness and the relay.
//!
//! All structs deny unknown fields and enforce strict caps and allowlists so neither a client
//! bug nor a tampered request can store arbitrary session transcripts, prompts, or secrets.

use serde::{Deserialize, Serialize};

use crate::{App, Crash, ErrorCount, MAX_LIST, MAX_STR, System, ToolUse, check_app, check_system};

/// Version of [`BugReport`]; the relay refuses other versions.
pub const BUG_REPORT_SCHEMA: u32 = 1;
/// Version of [`FeedbackReport`]; the relay refuses other versions.
pub const FEEDBACK_SCHEMA: u32 = 1;
/// Largest serialized bug report accepted by client and relay.
pub const MAX_BUG_REPORT_BYTES: usize = 32 * 1024;
/// Largest serialized feedback report accepted by client and relay.
pub const MAX_FEEDBACK_BYTES: usize = 8 * 1024;
/// Length of a report id: 128 random bits as lowercase hex.
pub const REPORT_ID_HEX_LEN: usize = 32;
pub const MIN_REPORT_TITLE_CHARS: usize = 3;
pub const MAX_REPORT_TITLE_CHARS: usize = 160;
pub const MIN_BUG_DESC_CHARS: usize = 10;
pub const MIN_FEEDBACK_CHARS: usize = 5;
pub const MAX_REPORT_BODY_CHARS: usize = 4_000;
pub const MAX_RECENT_TOOLS: usize = 32;
pub const MAX_LOG_LINES: usize = 64;
pub const MAX_LOG_LINE_BYTES: usize = 240;

/// Built-in tool names plus coarse buckets (`mcp`, `plugin`, `other`).
pub const ALLOWED_TOOL_NAMES: &[&str] = &[
    "read",
    "write",
    "edit",
    "multi_edit",
    "bash",
    "ask_question",
    "bg",
    "cron",
    "monitor",
    "grep",
    "glob",
    "ls",
    "symbols",
    "plan",
    "context",
    "agent",
    "webfetch",
    "websearch",
    "report_status",
    "ask_parent",
    "delegate",
    "memory",
    "batch",
    "skill",
    "skill_search",
    "tool",
    "mcp",
    "plugin",
    "other",
];

pub const ALLOWED_TOOL_STATUSES: &[&str] = &["running", "ok", "error", "backgrounded", "denied"];
pub const ALLOWED_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
pub const ALLOWED_MODES: &[&str] = &["build", "auto", "plan", "bypass"];

const OBVIOUS_SECRET_PREFIXES: &[&str] = &[
    "sk-ant-",
    "sk-or-v1-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "-----BEGIN ",
    "pled://pair/",
];

/// Report ids are 128 random bits as [`REPORT_ID_HEX_LEN`] lowercase hex digits.
pub fn valid_report_id(id: &str) -> bool {
    crate::lower_hex(id, REPORT_ID_HEX_LEN)
}

/// Validates a panic location emitted by `pled-harness-telemetry::crash::location`.
pub fn valid_crash_location(loc: &str) -> bool {
    if loc == "external" {
        return true;
    }
    let Some((path, line)) = loc.rsplit_once(':') else {
        return false;
    };
    path.starts_with("crates/pled-harness")
        && path.ends_with(".rs")
        && !path.contains("..")
        && !line.is_empty()
        && line.bytes().all(|b| b.is_ascii_digit())
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.'))
}

/// Fast dependency-free check for high-confidence secret or pairing-code prefixes.
pub fn contains_obvious_secret(text: &str) -> bool {
    OBVIOUS_SECRET_PREFIXES
        .iter()
        .any(|prefix| text.contains(prefix))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportSource {
    #[default]
    SlashCommand,
    Cli,
    Agent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BugCategory {
    #[default]
    General,
    Crash,
    Ui,
    Tools,
    Provider,
    Remote,
    Performance,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackCategory {
    Feature,
    #[default]
    Improvement,
    Ux,
    Performance,
    Other,
}

/// Coarse numeric/enum metadata of the active session; never prompts, paths, or session id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionDiag {
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub mode: String,
    pub zdr: bool,
    pub fusion: bool,
    pub agent_count: u32,
    pub item_count: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

/// One tool call in the recent trace: canonical tool name, status, and optional duration only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolTraceEntry {
    pub tool: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// Optional scrubbed diagnostics attached to a [`BugReport`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BugDiagnostics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionDiag>,
    #[serde(default)]
    pub tools: Vec<ToolUse>,
    #[serde(default)]
    pub recent_tools: Vec<ToolTraceEntry>,
    #[serde(default)]
    pub errors: Vec<ErrorCount>,
    #[serde(default)]
    pub crashes: Vec<Crash>,
    #[serde(default)]
    pub logs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BugReport {
    pub schema: u32,
    pub report_id: String,
    pub source: ReportSource,
    pub category: BugCategory,
    pub title: String,
    pub description: String,
    pub app: App,
    pub system: System,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<BugDiagnostics>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackReport {
    pub schema: u32,
    pub report_id: String,
    pub source: ReportSource,
    pub category: FeedbackCategory,
    pub message: String,
    pub app: App,
    pub os: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportReceipt {
    pub id: String,
}

impl BugReport {
    /// Checks schema version, report id, text bounds, allowlists, and diagnostic caps.
    pub fn check(&self) -> Result<(), String> {
        self.check_inner(true)
    }

    /// Preview variant: checks schema, caps, and allowlists while allowing empty/draft title and description.
    pub fn check_preview(&self) -> Result<(), String> {
        self.check_inner(false)
    }

    fn check_inner(&self, require_min_len: bool) -> Result<(), String> {
        if self.schema != BUG_REPORT_SCHEMA {
            return Err(format!(
                "bug report schema {} is not {BUG_REPORT_SCHEMA}",
                self.schema
            ));
        }
        if !valid_report_id(&self.report_id) {
            return Err("report_id must be 32 lowercase hex characters".to_owned());
        }
        let title_len = self.title.trim().chars().count();
        let title_min = if require_min_len {
            MIN_REPORT_TITLE_CHARS
        } else {
            0
        };
        if !(title_min..=MAX_REPORT_TITLE_CHARS).contains(&title_len) {
            return Err(format!(
                "title must be {title_min}..={MAX_REPORT_TITLE_CHARS} characters"
            ));
        }
        let desc_len = self.description.trim().chars().count();
        let desc_min = if require_min_len {
            MIN_BUG_DESC_CHARS
        } else {
            0
        };
        if !(desc_min..=MAX_REPORT_BODY_CHARS).contains(&desc_len) {
            return Err(format!(
                "description must be {desc_min}..={MAX_REPORT_BODY_CHARS} characters"
            ));
        }
        check_app(&self.app)?;
        check_system(&self.system)?;
        if let Some(diag) = &self.diagnostics {
            check_diagnostics(diag)?;
        }
        Ok(())
    }
}

impl FeedbackReport {
    /// Checks schema version, report id, message bounds, and app/OS caps.
    pub fn check(&self) -> Result<(), String> {
        if self.schema != FEEDBACK_SCHEMA {
            return Err(format!(
                "feedback schema {} is not {FEEDBACK_SCHEMA}",
                self.schema
            ));
        }
        if !valid_report_id(&self.report_id) {
            return Err("report_id must be 32 lowercase hex characters".to_owned());
        }
        let msg_len = self.message.trim().chars().count();
        if !(MIN_FEEDBACK_CHARS..=MAX_REPORT_BODY_CHARS).contains(&msg_len) {
            return Err(format!(
                "message must be {MIN_FEEDBACK_CHARS}..={MAX_REPORT_BODY_CHARS} characters"
            ));
        }
        check_app(&self.app)?;
        if self.os.len() > MAX_STR {
            return Err(format!("os is longer than {MAX_STR} bytes"));
        }
        Ok(())
    }
}

fn check_diagnostics(diag: &BugDiagnostics) -> Result<(), String> {
    if let Some(session) = &diag.session {
        if session.provider.len() > MAX_STR || session.model.len() > MAX_STR {
            return Err(format!("session route exceeds {MAX_STR} bytes"));
        }
        if !ALLOWED_EFFORTS.contains(&session.effort.as_str()) {
            return Err(format!("unexpected session effort '{}'", session.effort));
        }
        if !ALLOWED_MODES.contains(&session.mode.as_str()) {
            return Err(format!("unexpected session mode '{}'", session.mode));
        }
    }
    if diag.tools.len() > MAX_LIST {
        return Err(format!("tools has more than {MAX_LIST} entries"));
    }
    for tool in &diag.tools {
        if !ALLOWED_TOOL_NAMES.contains(&tool.tool.as_str()) {
            return Err(format!("disallowed tool name '{}'", tool.tool));
        }
    }
    if diag.recent_tools.len() > MAX_RECENT_TOOLS {
        return Err(format!(
            "recent_tools has more than {MAX_RECENT_TOOLS} entries"
        ));
    }
    for entry in &diag.recent_tools {
        if !ALLOWED_TOOL_NAMES.contains(&entry.tool.as_str()) {
            return Err(format!("disallowed tool name '{}'", entry.tool));
        }
        if !ALLOWED_TOOL_STATUSES.contains(&entry.status.as_str()) {
            return Err(format!("disallowed tool status '{}'", entry.status));
        }
    }
    if diag.errors.len() > MAX_LIST {
        return Err(format!("errors has more than {MAX_LIST} entries"));
    }
    for err in &diag.errors {
        if err.kind.len() > MAX_STR {
            return Err(format!("error kind exceeds {MAX_STR} bytes"));
        }
    }
    if diag.crashes.len() > MAX_LIST {
        return Err(format!("crashes has more than {MAX_LIST} entries"));
    }
    for crash in &diag.crashes {
        if crash.version.len() > MAX_STR || crash.location.len() > MAX_STR {
            return Err(format!("crash field exceeds {MAX_STR} bytes"));
        }
        if !valid_crash_location(&crash.location) {
            return Err("crash location is outside allowed format".to_owned());
        }
    }
    if diag.logs.len() > MAX_LOG_LINES {
        return Err(format!("logs has more than {MAX_LOG_LINES} entries"));
    }
    for line in &diag.logs {
        if line.len() > MAX_LOG_LINE_BYTES {
            return Err(format!("log line exceeds {MAX_LOG_LINE_BYTES} bytes"));
        }
        if line.contains(['\n', '\r']) {
            return Err("log lines must be single-line".to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "reports_tests.rs"]
mod reports_tests;
