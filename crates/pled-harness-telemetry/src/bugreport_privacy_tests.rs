use std::sync::Arc;

use pled_harness_telemetry_wire::{
    App, BUG_REPORT_SCHEMA, BugCategory, BugDiagnostics, BugReport, FEEDBACK_SCHEMA,
    FeedbackCategory, FeedbackReport, ReportSource, System,
};
use pled_harness_types::SecretSet;

use super::*;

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
        distro: None,
        libc: "glibc".into(),
        libc_version: None,
        display: "wayland".into(),
        cpu_level: "x86-64-v3".into(),
        cpu_features: vec![],
        cores: 8,
        ram_gib: 16,
    }
}

fn sample_report(title: &str, description: &str, logs: Vec<String>) -> BugReport {
    BugReport {
        schema: BUG_REPORT_SCHEMA,
        report_id: "0123456789abcdef".repeat(2),
        source: ReportSource::SlashCommand,
        category: BugCategory::Tools,
        title: title.into(),
        description: description.into(),
        app: sample_app(),
        system: sample_system(),
        diagnostics: Some(BugDiagnostics {
            logs,
            ..BugDiagnostics::default()
        }),
    }
}

fn sample_ctx() -> AuditContext {
    AuditContext {
        secrets: Arc::new(SecretSet::new([(
            "mycorp api key".into(),
            "corp_secret_token_987654321".into(),
        )])),
        session_id: Some("sess_alpha_12345".into()),
        cwd: Some("/work/private-repo".into()),
        home_dir: Some("/home/alice".into()),
        username: Some("alice".into()),
        hostname: Some("workstation-9".into()),
        custom_names: vec!["mycorp".into(), "internal_mcp".into()],
        session_paths: vec!["src/billing/secret_invoice.rs".into()],
        session_excerpts_strict: vec!["do not leak this snippet".into()],
        session_excerpts_body: vec![
            "This is a verbatim confidential prompt line from the active session.".into(),
        ],
    }
}

#[test]
fn scrub_log_files_filters_and_redacts_sensitive_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("daemon.log");
    let contents = [
        "2026-12-25T10:00:00.000Z INFO  pled_harness_core: ignored info line",
        "2026-12-25T10:00:01.000Z WARN  hyper::proto: ignored dependency warn",
        "2026-12-25T10:00:02.000Z ERROR pled_harness_core: fail corp_secret_token_987654321 sess_alpha_12345 /home/alice/x /work/private-repo/a.rs alice@example.com 10.20.30.40 mycorp workstation-9 sk-ant-api03-abcdefgh",
        "2026-12-25T10:00:03.000Z WARN  pled_harness_core: leaked do not leak this snippet here",
    ]
    .join("\n");
    std::fs::write(&log_path, contents).unwrap();

    let ctx = sample_ctx();
    let (lines, dropped) = scrub_log_files(&[log_path], &ctx);
    assert_eq!(dropped, 1);
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    for forbidden in [
        "corp_secret_token_987654321",
        "sess_alpha_12345",
        "/home/alice",
        "/work/private-repo",
        "alice@example.com",
        "10.20.30.40",
        "mycorp",
        "workstation-9",
        "sk-ant-",
    ] {
        assert!(!line.contains(forbidden), "leaked {forbidden}: {line}");
    }
    assert!(line.contains("[REDACTED]"));
}

#[test]
fn verify_bug_report_blocks_secrets_paths_and_session_excerpts() {
    let ctx = sample_ctx();
    let clean = sample_report(
        "Picker clips button",
        "The sort chip clips on a narrow window layout.",
        vec!["2026-12-25T10:00:02.000Z WARN  pled_harness_core: retry timeout".into()],
    );
    let ok = verify_bug_report(&clean, &ctx).expect("clean report should pass");
    assert!(ok.diagnostics_included);
    assert_eq!(ok.scrubbed_log_lines, 1);

    let secret = sample_report(
        "Auth bug",
        "Failed with corp_secret_token_987654321 in header.",
        vec![],
    );
    let err = verify_bug_report(&secret, &ctx).unwrap_err();
    assert_eq!(err, PrivacyViolation::SecretDetected("known daemon secret"));
    assert!(!err.to_string().contains("corp_secret_token"));

    let sid = sample_report("Crash bug", "Happened inside sess_alpha_12345.", vec![]);
    assert_eq!(
        verify_bug_report(&sid, &ctx),
        Err(PrivacyViolation::SessionIdLeak)
    );

    let cwd = sample_report("Path bug", "Repo at /work/private-repo had issue.", vec![]);
    assert_eq!(
        verify_bug_report(&cwd, &ctx),
        Err(PrivacyViolation::PathLeak("working directory"))
    );

    let path = sample_report(
        "Edit bug",
        "Editing src/billing/secret_invoice.rs failed.",
        vec![],
    );
    assert_eq!(
        verify_bug_report(&path, &ctx),
        Err(PrivacyViolation::PathLeak("session file path"))
    );

    let excerpt = sample_report(
        "Copied text",
        "This is a verbatim confidential prompt line from the active session.",
        vec![],
    );
    assert_eq!(
        verify_bug_report(&excerpt, &ctx),
        Err(PrivacyViolation::SessionContentLeak("report text"))
    );
}

#[test]
fn verify_feedback_blocks_sensitive_content() {
    let ctx = sample_ctx();
    let ok = FeedbackReport {
        schema: FEEDBACK_SCHEMA,
        report_id: "0123456789abcdef".repeat(2),
        source: ReportSource::SlashCommand,
        category: FeedbackCategory::Improvement,
        message: "Add a shortcut to reopen the last closed session.".into(),
        app: sample_app(),
        os: "linux".into(),
    };
    assert!(verify_feedback(&ok, &ctx).is_ok());

    let mut bad = ok;
    bad.message = "Check /home/alice/project please.".into();
    assert_eq!(
        verify_feedback(&bad, &ctx),
        Err(PrivacyViolation::PathLeak("home directory"))
    );
}

#[test]
fn scrub_preserves_urls_and_handles_ipv6_username_and_hostname() {
    let url_line =
        "2026-12-25T10:00:02.000Z WARN  pled_harness_core: POST https://pled.sh/v1/relay failed";
    let ctx = sample_ctx();
    let scrubbed = scrub_line(url_line, &ctx);
    assert!(
        scrubbed.contains("https://pled.sh/v1/relay"),
        "URL was mangled: {scrubbed}"
    );
    assert!(!contains_user_path("https://pled.sh/users/profile"));
    assert!(contains_user_path("C:\\Users\\alice\\file.txt"));

    // IPv6 scrubbing & detection vs safe colon tokens.
    let ipv6_line = "2026-12-25T10:00:02.000Z WARN  pled_harness_core: peer 2001:db8::1 fe80::1 loopback ::1 bare :: fn std::io::Error user alice malice";
    let scrubbed_v6 = scrub_line(ipv6_line, &ctx);
    assert!(!scrubbed_v6.contains("2001:db8::1"), "{scrubbed_v6}");
    assert!(!scrubbed_v6.contains("fe80::1"), "{scrubbed_v6}");
    assert!(scrubbed_v6.contains("::1"), "{scrubbed_v6}");
    assert!(scrubbed_v6.contains(":: fn"), "{scrubbed_v6}");
    assert!(scrubbed_v6.contains("std::io::Error"), "{scrubbed_v6}");
    assert!(scrubbed_v6.contains("<user>"), "{scrubbed_v6}");
    assert!(scrubbed_v6.contains("malice"), "{scrubbed_v6}");
    assert!(!contains_non_loopback_ip(
        "::1 and :: and 12:34:56 and std::io::Error"
    ));
    assert!(contains_non_loopback_ip("dial 2001:db8::1 failed"));

    // Hostname is rejected in diagnostics, localhost is allowed.
    let host_leak = sample_report(
        "Timeout",
        "Request timed out repeatedly during tool execution.",
        vec!["2026-12-25T10:00:02.000Z WARN  pled_harness_core: host workstation-9".into()],
    );
    assert_eq!(
        verify_bug_report(&host_leak, &ctx),
        Err(PrivacyViolation::PiiLeak("hostname"))
    );
    let mut local_ctx = ctx.clone();
    local_ctx.hostname = Some("localhost".into());
    let local_ok = sample_report(
        "Timeout",
        "Request timed out repeatedly during tool execution.",
        vec!["2026-12-25T10:00:02.000Z WARN  pled_harness_core: host localhost".into()],
    );
    assert!(verify_bug_report(&local_ok, &local_ctx).is_ok());

    // Preview allows empty draft title/description while still blocking leaks.
    let draft = sample_report("", "", vec![]);
    assert!(verify_bug_report(&draft, &ctx).is_err());
    assert!(verify_bug_report_preview(&draft, &ctx, 0).is_ok());
    let draft_leak = sample_report("", "corp_secret_token_987654321", vec![]);
    assert_eq!(
        verify_bug_report_preview(&draft_leak, &ctx, 0),
        Err(PrivacyViolation::SecretDetected("known daemon secret"))
    );

    // Emails in user title/description/feedback are blocked, while asset/code tokens pass.
    let email_desc = sample_report(
        "Crash report",
        "Contact me at qa@example.com for more details.",
        vec![],
    );
    assert_eq!(
        verify_bug_report(&email_desc, &ctx),
        Err(PrivacyViolation::PiiLeak("email address"))
    );
    let non_emails = sample_report(
        "Asset icon@2x.png and @scope/pkg",
        "See foo@bar.rs and crate@1.2.3 and a@.com for repro.",
        vec![],
    );
    assert!(verify_bug_report(&non_emails, &ctx).is_ok());
}
