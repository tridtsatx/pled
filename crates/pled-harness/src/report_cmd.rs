//! `pled bugreport` and `pled feedback`: anonymous, privacy-checked reports.
//!
//! Inside a session (`PLED_SESSION` set), requests always go through the session's daemon
//! (`spawn_daemon = false`) with `ReportSource::Agent` so session excerpts and ZDR checks are
//! never bypassed. Outside a session, the CLI prefers an existing daemon and falls back to
//! standalone collection with a local [`AuditContext`].

use std::collections::BTreeMap;
use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use pled_harness_auth::store::AuthStore;
use pled_harness_client::{Client, ClientOptions};
use pled_harness_config::Paths;
use pled_harness_telemetry::{
    AuditContext, BugCategory as WireBugCategory, BugDiagnostics,
    FeedbackCategory as WireFeedbackCategory, ReportSource as WireReportSource, app_from_version,
    build_bug_report, build_feedback, crash, files::Files, scrub_log_files, send, system,
    verify_bug_report_preview, verify_feedback,
};
use pled_harness_types::SecretSet;
use pled_harness_types::{
    BugCategory, BugReportPreview, Config, FeedbackCategory, Reply, ReportSource, Request,
    SessionId,
};

use crate::cli::mcp_call::SessionEnv;

const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_STDIN_BYTES: u64 = 64 * 1024;

pub struct BugreportArgs {
    pub title: Option<String>,
    pub description: Option<String>,
    pub category: BugCategory,
    pub no_diagnostics: bool,
    pub dry_run: bool,
    pub json: bool,
}

pub struct FeedbackArgs {
    pub message: Option<String>,
    pub category: FeedbackCategory,
    pub dry_run: bool,
    pub json: bool,
}

pub fn run_bugreport(
    args: BugreportArgs,
    socket: Option<PathBuf>,
    paths: &Paths,
    config: &Config,
) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let is_term = stdin.is_terminal();
    let description = resolve_text(args.description, stdin.lock(), is_term)?;
    let title = args.title.unwrap_or_default().trim().to_owned();
    if !args.dry_run {
        if title.is_empty() {
            bail!("missing --title (required unless --dry-run)");
        }
        if description.is_empty() {
            bail!("missing --description (pass -d <text> or pipe stdin)");
        }
    }

    let env = SessionEnv::from_env();
    let source = if env.is_some() {
        ReportSource::Agent
    } else {
        ReportSource::Cli
    };
    let req = if args.dry_run {
        Request::PreviewBugReport {
            session: env.as_ref().map(|e| e.session.clone()),
            source,
            category: args.category,
            title: title.clone(),
            description: description.clone(),
            include_diagnostics: !args.no_diagnostics,
        }
    } else {
        Request::SubmitBugReport {
            session: env.as_ref().map(|e| e.session.clone()),
            source,
            category: args.category,
            title: title.clone(),
            description: description.clone(),
            include_diagnostics: !args.no_diagnostics,
        }
    };

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("failed to create tokio runtime")?;

    if let Some(env) = env {
        let reply = send_via_daemon(env.socket, paths, req, &rt)
            .context("cannot reach the pled daemon of this session")?;
        return print_bugreport_reply(reply, args.dry_run, args.json);
    }

    if let Ok(reply) = send_via_daemon(socket, paths, req, &rt) {
        return print_bugreport_reply(reply, args.dry_run, args.json);
    }

    let auth = AuthStore::load_from(paths.auth_file()).ok();
    let ctx = build_standalone_audit_ctx(config, auth.as_ref(), None);
    let (diagnostics, dropped_logs) = if !args.no_diagnostics {
        let crashes = crash::read(&Files::in_dir(&paths.state_dir));
        let log_paths = [paths.daemon_log(), paths.client_log()];
        let (logs, dropped) = scrub_log_files(&log_paths, &ctx);
        (
            Some(BugDiagnostics {
                session: None,
                tools: Vec::new(),
                recent_tools: Vec::new(),
                errors: Vec::new(),
                crashes,
                logs,
            }),
            dropped,
        )
    } else {
        (None, 0)
    };
    let app = app_from_version(pled_harness_config::APP_VERSION, vec!["cli".to_owned()]);
    let report = build_bug_report(
        WireReportSource::Cli,
        to_wire_bug_category(args.category),
        title,
        description,
        app,
        system::collect(),
        diagnostics,
    );
    if args.dry_run {
        let payload_json =
            serde_json::to_string_pretty(&report).context("cannot serialize bug report preview")?;
        let privacy = match verify_bug_report_preview(&report, &ctx, dropped_logs) {
            Ok(ok) => pled_harness_types::PrivacyCheckSummary {
                checked_bytes: ok.checked_bytes,
                scrubbed_log_lines: ok.scrubbed_log_lines,
                dropped_log_lines: ok.dropped_log_lines,
                diagnostics_included: ok.diagnostics_included,
                passed: true,
                violation: None,
            },
            Err(err) => pled_harness_types::PrivacyCheckSummary {
                checked_bytes: u32::try_from(payload_json.len()).unwrap_or(u32::MAX),
                scrubbed_log_lines: report
                    .diagnostics
                    .as_ref()
                    .map_or(0, |d| u32::try_from(d.logs.len()).unwrap_or(u32::MAX)),
                dropped_log_lines: dropped_logs,
                diagnostics_included: report.diagnostics.is_some(),
                passed: false,
                violation: Some(err.to_string()),
            },
        };
        return print_preview(
            &BugReportPreview {
                payload_json,
                privacy,
            },
            args.json,
        );
    }

    let receipt = rt
        .block_on(send::post_bug_report(
            &config.telemetry.url,
            config.provider.proxy.as_deref(),
            &report,
            &ctx,
        ))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    print_submitted(&receipt.id, args.json)
}

pub fn run_feedback(
    args: FeedbackArgs,
    socket: Option<PathBuf>,
    paths: &Paths,
    config: &Config,
) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let is_term = stdin.is_terminal();
    let message = resolve_text(args.message, stdin.lock(), is_term)?;
    if message.is_empty() {
        bail!("missing feedback message (pass text or pipe stdin)");
    }

    let env = SessionEnv::from_env();
    let source = if env.is_some() {
        ReportSource::Agent
    } else {
        ReportSource::Cli
    };

    if args.dry_run {
        let auth = AuthStore::load_from(paths.auth_file()).ok();
        let ctx =
            build_standalone_audit_ctx(config, auth.as_ref(), env.as_ref().map(|e| &e.session));
        let app = app_from_version(pled_harness_config::APP_VERSION, vec!["cli".to_owned()]);
        let report = build_feedback(
            to_wire_source(source),
            to_wire_feedback_category(args.category),
            message,
            app,
            std::env::consts::OS,
        );
        let payload_json =
            serde_json::to_string_pretty(&report).context("cannot serialize feedback preview")?;
        let (passed, violation, checked_bytes) = match verify_feedback(&report, &ctx) {
            Ok(ok) => (true, None, ok.checked_bytes),
            Err(err) => (
                false,
                Some(err.to_string()),
                u32::try_from(payload_json.len()).unwrap_or(u32::MAX),
            ),
        };
        let preview = BugReportPreview {
            payload_json,
            privacy: pled_harness_types::PrivacyCheckSummary {
                checked_bytes,
                scrubbed_log_lines: 0,
                dropped_log_lines: 0,
                diagnostics_included: false,
                passed,
                violation,
            },
        };
        return print_preview(&preview, args.json);
    }

    let req = Request::SubmitFeedback {
        session: env.as_ref().map(|e| e.session.clone()),
        source,
        category: args.category,
        message: message.clone(),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("failed to create tokio runtime")?;

    if let Some(env) = env {
        let reply = send_via_daemon(env.socket, paths, req, &rt)
            .context("cannot reach the pled daemon of this session")?;
        return print_submit_reply(reply, args.json);
    }

    if let Ok(reply) = send_via_daemon(socket, paths, req, &rt) {
        return print_submit_reply(reply, args.json);
    }

    let auth = AuthStore::load_from(paths.auth_file()).ok();
    let ctx = build_standalone_audit_ctx(config, auth.as_ref(), None);
    let app = app_from_version(pled_harness_config::APP_VERSION, vec!["cli".to_owned()]);
    let report = build_feedback(
        WireReportSource::Cli,
        to_wire_feedback_category(args.category),
        message,
        app,
        std::env::consts::OS,
    );
    let receipt = rt
        .block_on(send::post_feedback(
            &config.telemetry.url,
            config.provider.proxy.as_deref(),
            &report,
            &ctx,
        ))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    print_submitted(&receipt.id, args.json)
}

fn send_via_daemon(
    socket: Option<PathBuf>,
    paths: &Paths,
    req: Request,
    rt: &tokio::runtime::Runtime,
) -> anyhow::Result<Reply> {
    let paths = paths.clone();
    rt.block_on(async move {
        let mut options = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
        options.socket = socket;
        options.spawn_daemon = false;
        options.request_timeout = REPLY_TIMEOUT;
        let (client, _events) = Client::connect(options).await?;
        client.request(req).await.context("daemon request failed")
    })
}

fn print_bugreport_reply(reply: Reply, dry_run: bool, json: bool) -> anyhow::Result<()> {
    if dry_run {
        match reply {
            Reply::BugReportPreview(preview) => print_preview(&preview, json),
            Reply::Error { message } => bail!("{message}"),
            other => bail!("unexpected reply: {other:?}"),
        }
    } else {
        print_submit_reply(reply, json)
    }
}

fn print_submit_reply(reply: Reply, json: bool) -> anyhow::Result<()> {
    match reply {
        Reply::ReportSubmitted { id } => print_submitted(&id, json),
        Reply::Error { message } => bail!("{message}"),
        other => bail!("unexpected reply: {other:?}"),
    }
}

fn print_preview(preview: &BugReportPreview, json: bool) -> anyhow::Result<()> {
    if json {
        let out = serde_json::json!({
            "dry_run": true,
            "privacy": {
                "passed": preview.privacy.passed,
                "checked_bytes": preview.privacy.checked_bytes,
                "scrubbed_log_lines": preview.privacy.scrubbed_log_lines,
                "dropped_log_lines": preview.privacy.dropped_log_lines,
                "diagnostics_included": preview.privacy.diagnostics_included,
                "violation": preview.privacy.violation,
            },
            "payload": serde_json::from_str::<serde_json::Value>(&preview.payload_json)
                .unwrap_or(serde_json::Value::Null),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        if preview.privacy.passed {
            println!(
                "Privacy check: PASSED ({} bytes, {} log lines kept, {} dropped)",
                preview.privacy.checked_bytes,
                preview.privacy.scrubbed_log_lines,
                preview.privacy.dropped_log_lines
            );
        } else {
            println!(
                "Privacy check: BLOCKED ({})",
                preview.privacy.violation.as_deref().unwrap_or("unknown")
            );
        }
        println!("{}", preview.payload_json);
    }
    if !preview.privacy.passed {
        bail!(
            "privacy check blocked the report: {}",
            preview.privacy.violation.as_deref().unwrap_or("unknown")
        );
    }
    Ok(())
}

fn print_submitted(id: &str, json: bool) -> anyhow::Result<()> {
    if json {
        println!("{}", serde_json::json!({ "submitted": true, "id": id }));
    } else {
        println!("Submitted anonymous report #{id}");
    }
    Ok(())
}

pub(crate) fn resolve_text(
    arg: Option<String>,
    mut stdin: impl Read,
    stdin_is_terminal: bool,
) -> anyhow::Result<String> {
    match arg.as_deref() {
        Some("-") => read_stdin(&mut stdin),
        Some(text) => Ok(text.trim().to_owned()),
        None if !stdin_is_terminal => read_stdin(&mut stdin),
        None => Ok(String::new()),
    }
}

fn read_stdin(stdin: &mut impl Read) -> anyhow::Result<String> {
    let mut text = String::new();
    stdin
        .take(MAX_STDIN_BYTES + 1)
        .read_to_string(&mut text)
        .context("cannot read report text from stdin")?;
    if text.len() as u64 > MAX_STDIN_BYTES {
        bail!("stdin input exceeds {MAX_STDIN_BYTES} bytes");
    }
    Ok(text.trim().to_owned())
}

pub(crate) fn build_standalone_audit_ctx(
    config: &Config,
    auth: Option<&AuthStore>,
    session_id: Option<&SessionId>,
) -> AuditContext {
    let mut custom_names = Vec::new();
    for id in config.providers.keys() {
        if id.len() >= 3 {
            custom_names.push(id.clone());
        }
    }
    for name in config.mcp.servers.keys() {
        if name.len() >= 3 {
            custom_names.push(name.clone());
        }
    }
    AuditContext {
        secrets: Arc::new(collect_standalone_secrets(config, auth)),
        session_id: session_id.map(|s| s.as_str().to_owned()),
        cwd: std::env::current_dir()
            .ok()
            .map(|p| p.to_string_lossy().into_owned()),
        home_dir: std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok(),
        username: std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .ok(),
        hostname: std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .ok(),
        custom_names,
        ..AuditContext::default()
    }
}

fn collect_standalone_secrets(config: &Config, auth: Option<&AuthStore>) -> SecretSet {
    let mut found: Vec<(String, String)> = Vec::new();
    for (id, provider) in &config.providers {
        if let Some(key) = &provider.api_key {
            found.push((format!("{id} api key"), key.clone()));
        }
        if let Some(var) = &provider.api_key_env
            && let Ok(key) = std::env::var(var.trim())
        {
            found.push((format!("{id} api key"), key));
        }
        push_secret_headers(&mut found, id, &provider.headers);
    }
    for builtin in pled_harness_config::builtin_provider_metas() {
        if let Some(key) = builtin.env_key() {
            found.push((format!("{} api key", builtin.id), key));
        }
    }
    if let Some(store) = auth {
        for (provider, account) in store.all_accounts() {
            found.push((format!("{provider} access token"), account.access.clone()));
            if let Some(refresh) = &account.refresh {
                found.push((format!("{provider} refresh token"), refresh.clone()));
            }
        }
    }
    for (name, server) in &config.mcp.servers {
        let owner = format!("mcp {name}");
        push_secret_headers(&mut found, &owner, &server.headers);
        for (var, value) in &server.env {
            if names_a_secret(var) {
                found.push((format!("{owner} {var}"), value.clone()));
            }
        }
    }
    SecretSet::new(found)
}

fn names_a_secret(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "auth",
        "key",
        "token",
        "secret",
        "passw",
        "credential",
        "cookie",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

fn push_secret_headers(
    found: &mut Vec<(String, String)>,
    owner: &str,
    headers: &BTreeMap<String, String>,
) {
    for (name, value) in headers {
        if !names_a_secret(name) {
            continue;
        }
        let what = format!("{owner} {name} header");
        if let Some((_, credential)) = value.trim().rsplit_once(' ') {
            found.push((what.clone(), credential.to_string()));
        }
        found.push((what, value.clone()));
    }
}

fn to_wire_source(source: ReportSource) -> WireReportSource {
    match source {
        ReportSource::SlashCommand => WireReportSource::SlashCommand,
        ReportSource::Cli => WireReportSource::Cli,
        ReportSource::Agent => WireReportSource::Agent,
    }
}

fn to_wire_bug_category(cat: BugCategory) -> WireBugCategory {
    match cat {
        BugCategory::General => WireBugCategory::General,
        BugCategory::Crash => WireBugCategory::Crash,
        BugCategory::Ui => WireBugCategory::Ui,
        BugCategory::Tools => WireBugCategory::Tools,
        BugCategory::Provider => WireBugCategory::Provider,
        BugCategory::Remote => WireBugCategory::Remote,
        BugCategory::Performance => WireBugCategory::Performance,
        BugCategory::Other => WireBugCategory::Other,
    }
}

fn to_wire_feedback_category(cat: FeedbackCategory) -> WireFeedbackCategory {
    match cat {
        FeedbackCategory::Feature => WireFeedbackCategory::Feature,
        FeedbackCategory::Improvement => WireFeedbackCategory::Improvement,
        FeedbackCategory::Ux => WireFeedbackCategory::Ux,
        FeedbackCategory::Performance => WireFeedbackCategory::Performance,
        FeedbackCategory::Other => WireFeedbackCategory::Other,
    }
}

#[cfg(test)]
#[path = "report_cmd_tests.rs"]
mod report_cmd_tests;
