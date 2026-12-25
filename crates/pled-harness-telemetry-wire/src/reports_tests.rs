use super::*;
use crate::{App, Crash, System, ToolUse};

fn sample_app() -> App {
    App {
        version: "1.2.1".into(),
        commit: "abc1234".into(),
        variant: "dev".into(),
        frontends: vec!["gui".into()],
    }
}

fn sample_system() -> System {
    System {
        os: "linux".into(),
        kernel: "6.8.0".into(),
        distro: Some("ubuntu".into()),
        libc: "glibc".into(),
        libc_version: Some("2.39".into()),
        display: "wayland".into(),
        cpu_level: "x86-64-v3".into(),
        cpu_features: vec!["avx2".into()],
        cores: 8,
        ram_gib: 16,
    }
}

fn valid_id_32() -> String {
    "0123456789abcdef".repeat(2)
}

fn sample_bug() -> BugReport {
    BugReport {
        schema: BUG_REPORT_SCHEMA,
        report_id: valid_id_32(),
        source: ReportSource::SlashCommand,
        category: BugCategory::Tools,
        title: "Tool output clipped early".into(),
        description: "Running a long command trimmed the tail unexpectedly.".into(),
        app: sample_app(),
        system: sample_system(),
        diagnostics: Some(BugDiagnostics {
            session: Some(SessionDiag {
                provider: "openai".into(),
                model: "gpt-6.2-sol".into(),
                effort: "high".into(),
                mode: "build".into(),
                zdr: false,
                fusion: false,
                agent_count: 1,
                item_count: 12,
                input_tokens: 1000,
                output_tokens: 200,
                cache_read_tokens: 800,
                cache_write_tokens: 0,
            }),
            tools: vec![ToolUse {
                tool: "bash".into(),
                calls: 3,
                failed: 1,
            }],
            recent_tools: vec![ToolTraceEntry {
                tool: "mcp".into(),
                status: "error".into(),
                duration_ms: Some(42),
            }],
            errors: vec![],
            crashes: vec![Crash {
                at: 100,
                location: "crates/pled-harness-core/src/core.rs:42".into(),
                version: "1.2.1".into(),
            }],
            logs: vec!["2026-12-25T10:00:00.000Z WARN  pled_harness_core: timeout".into()],
        }),
    }
}

#[test]
fn bug_report_round_trips_and_rejects_unknown_fields() {
    let bug = sample_bug();
    assert!(bug.check().is_ok());
    let json = serde_json::to_string(&bug).unwrap();
    let back: BugReport = serde_json::from_str(&json).unwrap();
    assert_eq!(back, bug);
    let extra = json.replacen('{', "{\"prompt\":\"secret\",", 1);
    assert!(serde_json::from_str::<BugReport>(&extra).is_err());
}

#[test]
fn feedback_round_trips_and_enforces_bounds() {
    let fb = FeedbackReport {
        schema: FEEDBACK_SCHEMA,
        report_id: valid_id_32(),
        source: ReportSource::Cli,
        category: FeedbackCategory::Feature,
        message: "Please add session tags.".into(),
        app: sample_app(),
        os: "linux".into(),
    };
    assert!(fb.check().is_ok());
    let json = serde_json::to_string(&fb).unwrap();
    assert_eq!(serde_json::from_str::<FeedbackReport>(&json).unwrap(), fb);
    let extra = json.replacen('{', "{\"cwd\":\"/home/u\",", 1);
    assert!(serde_json::from_str::<FeedbackReport>(&extra).is_err());

    let mut short = fb;
    short.message = "hi".into();
    assert!(short.check().is_err());
}

#[test]
fn diagnostics_enforce_allowlists_and_single_line_logs() {
    let mut bad_tool = sample_bug();
    bad_tool.diagnostics.as_mut().unwrap().recent_tools[0].tool = "secret_mcp__drop_db".into();
    assert!(bad_tool.check().is_err());

    let mut bad_status = sample_bug();
    bad_status.diagnostics.as_mut().unwrap().recent_tools[0].status = "leaked".into();
    assert!(bad_status.check().is_err());

    let mut bad_effort = sample_bug();
    bad_effort
        .diagnostics
        .as_mut()
        .unwrap()
        .session
        .as_mut()
        .unwrap()
        .effort = "turbo".into();
    assert!(bad_effort.check().is_err());

    let mut bad_crash = sample_bug();
    bad_crash.diagnostics.as_mut().unwrap().crashes[0].location = "/home/alice/secret.rs:1".into();
    assert!(bad_crash.check().is_err());

    let mut multiline_log = sample_bug();
    multiline_log.diagnostics.as_mut().unwrap().logs = vec!["line1\nline2".into()];
    assert!(multiline_log.check().is_err());
}

#[test]
fn obvious_secret_prefixes_are_caught() {
    assert!(contains_obvious_secret("sk-ant-api03-123456"));
    assert!(contains_obvious_secret("ghp_abc123"));
    assert!(contains_obvious_secret(concat!(
        "-----BEGIN OPENSSH ",
        "PRIVATE KEY-----"
    )));
    assert!(contains_obvious_secret("pled://pair/1/abc"));
    assert!(!contains_obvious_secret("normal bug report description"));
}
