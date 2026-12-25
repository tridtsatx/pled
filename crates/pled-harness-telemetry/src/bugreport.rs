//! Builders for anonymous [`BugReport`] and [`FeedbackReport`] payloads.

use pled_harness_telemetry_wire::{
    ALLOWED_TOOL_NAMES, App, BUG_REPORT_SCHEMA, BugCategory, BugDiagnostics, BugReport,
    FEEDBACK_SCHEMA, FeedbackCategory, FeedbackReport, ReportSource, System,
};

use crate::counters::cap_str;
use crate::report::AppFacts;

/// Generates a random 128-bit report identifier as 32 lowercase hex characters.
pub fn generate_report_id() -> String {
    let bytes: [u8; 16] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Maps any tool name onto the wire allowlist; MCP and unknown names collapse to coarse buckets.
pub fn canonical_tool_name(name: &str) -> String {
    if name != "mcp" && name != "plugin" && name != "other" && ALLOWED_TOOL_NAMES.contains(&name) {
        name.to_owned()
    } else if name.contains("__") {
        "mcp".to_owned()
    } else {
        "other".to_owned()
    }
}

pub fn app_from_version(app_version: &str, frontends: Vec<String>) -> App {
    let facts = AppFacts::from_app_version(app_version);
    App {
        version: facts.version,
        commit: facts.commit,
        variant: facts.variant,
        frontends,
    }
}

pub fn build_bug_report(
    source: ReportSource,
    category: BugCategory,
    title: String,
    description: String,
    app: App,
    system: System,
    diagnostics: Option<BugDiagnostics>,
) -> BugReport {
    BugReport {
        schema: BUG_REPORT_SCHEMA,
        report_id: generate_report_id(),
        source,
        category,
        title: title.trim().to_owned(),
        description: description.trim().to_owned(),
        app,
        system,
        diagnostics,
    }
}

pub fn build_feedback(
    source: ReportSource,
    category: FeedbackCategory,
    message: String,
    app: App,
    os: &str,
) -> FeedbackReport {
    FeedbackReport {
        schema: FEEDBACK_SCHEMA,
        report_id: generate_report_id(),
        source,
        category,
        message: message.trim().to_owned(),
        app,
        os: cap_str(os),
    }
}
