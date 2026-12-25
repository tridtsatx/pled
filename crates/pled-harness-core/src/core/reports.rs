//! Daemon handlers for anonymous bug reports and feedback (`Request::PreviewBugReport`,
//! `Request::SubmitBugReport`, `Request::SubmitFeedback`).
//!
//! Diagnostics are built strictly from allowlisted counters, enums, and scrubbed log lines;
//! session prompts, answers, tool arguments/outputs, paths, and IDs are extracted solely into
//! [`AuditContext`] to verify that none of them leak before leaving the machine.

use std::collections::BTreeMap;

use pled_harness_telemetry::{
    AuditContext, BugCategory as WireBugCategory, BugDiagnostics, BugReport,
    FeedbackCategory as WireFeedbackCategory, ReportSource as WireReportSource, SessionDiag,
    ToolTraceEntry, ToolUse, app_from_version, build_bug_report, build_feedback,
    canonical_tool_name, crash, files::Files, scrub_log_files, send, system,
    verify_bug_report_preview, verify_feedback,
};
use pled_harness_types::{
    BugCategory, BugReportPreview, Config, Effort, FeedbackCategory, Mode, PrivacyCheckSummary,
    Reply, ReportSource, Request, SessionId, ToolStatus, TranscriptKind,
};

use super::Core;
use crate::session::Session;

const MAX_EXCERPTS: usize = 256;
const MAX_RECENT_TOOLS: usize = 32;
const MIN_STRICT_EXCERPT_CHARS: usize = 20;
const MIN_BODY_EXCERPT_CHARS: usize = 48;
const EXCERPT_WINDOW_CHARS: usize = 64;

struct BuiltBug {
    report: BugReport,
    audit_ctx: AuditContext,
    dropped_logs: u32,
}

impl Core {
    pub(crate) async fn handle_reports(&self, req: &Request) -> Option<Reply> {
        let config = self.config();
        match req {
            Request::PreviewBugReport {
                session,
                source,
                category,
                title,
                description,
                include_diagnostics,
            } => {
                if let Err(msg) = self.check_report_zdr(session.as_ref(), *source) {
                    return Some(Reply::Error { message: msg });
                }
                let built = self.build_bug_with_audit(
                    &config,
                    session.as_ref(),
                    *source,
                    *category,
                    title.clone(),
                    description.clone(),
                    *include_diagnostics,
                );
                let payload_json = match serde_json::to_string_pretty(&built.report) {
                    Ok(json) => json,
                    Err(err) => {
                        return Some(Reply::Error {
                            message: format!("cannot serialize bug report preview: {err}"),
                        });
                    }
                };
                let privacy = match verify_bug_report_preview(
                    &built.report,
                    &built.audit_ctx,
                    built.dropped_logs,
                ) {
                    Ok(ok) => PrivacyCheckSummary {
                        checked_bytes: ok.checked_bytes,
                        scrubbed_log_lines: ok.scrubbed_log_lines,
                        dropped_log_lines: ok.dropped_log_lines,
                        diagnostics_included: ok.diagnostics_included,
                        passed: true,
                        violation: None,
                    },
                    Err(err) => PrivacyCheckSummary {
                        checked_bytes: u32::try_from(payload_json.len()).unwrap_or(u32::MAX),
                        scrubbed_log_lines: built
                            .report
                            .diagnostics
                            .as_ref()
                            .map_or(0, |d| u32::try_from(d.logs.len()).unwrap_or(u32::MAX)),
                        dropped_log_lines: built.dropped_logs,
                        diagnostics_included: built.report.diagnostics.is_some(),
                        passed: false,
                        violation: Some(err.to_string()),
                    },
                };
                Some(Reply::BugReportPreview(Box::new(BugReportPreview {
                    payload_json,
                    privacy,
                })))
            }
            Request::SubmitBugReport {
                session,
                source,
                category,
                title,
                description,
                include_diagnostics,
            } => {
                if let Err(msg) = self.check_report_zdr(session.as_ref(), *source) {
                    return Some(Reply::Error { message: msg });
                }
                let built = self.build_bug_with_audit(
                    &config,
                    session.as_ref(),
                    *source,
                    *category,
                    title.clone(),
                    description.clone(),
                    *include_diagnostics,
                );
                let result = send::post_bug_report(
                    &config.telemetry.url,
                    config.provider.proxy.as_deref(),
                    &built.report,
                    &built.audit_ctx,
                )
                .await;
                Some(match result {
                    Ok(receipt) => Reply::ReportSubmitted { id: receipt.id },
                    Err(err) => Reply::Error {
                        message: err.to_string(),
                    },
                })
            }
            Request::SubmitFeedback {
                session,
                source,
                category,
                message,
            } => {
                if let Err(msg) = self.check_report_zdr(session.as_ref(), *source) {
                    return Some(Reply::Error { message: msg });
                }
                let open_session = session.as_ref().and_then(|sid| self.session(sid));
                let audit_ctx = self.build_audit_context(&config, open_session.as_deref());
                let app = app_from_version(&self.deps.app_version, Vec::new());
                let report = build_feedback(
                    to_wire_source(*source),
                    to_wire_feedback_category(*category),
                    message.clone(),
                    app,
                    std::env::consts::OS,
                );
                if let Err(err) = verify_feedback(&report, &audit_ctx) {
                    return Some(Reply::Error {
                        message: err.to_string(),
                    });
                }
                let result = send::post_feedback(
                    &config.telemetry.url,
                    config.provider.proxy.as_deref(),
                    &report,
                    &audit_ctx,
                )
                .await;
                Some(match result {
                    Ok(receipt) => Reply::ReportSubmitted { id: receipt.id },
                    Err(err) => Reply::Error {
                        message: err.to_string(),
                    },
                })
            }
            _ => None,
        }
    }

    fn check_report_zdr(
        &self,
        session: Option<&SessionId>,
        source: ReportSource,
    ) -> Result<(), String> {
        if source != ReportSource::Agent {
            return Ok(());
        }
        if let Some(sid) = session
            && let Some(open) = self.session(sid)
            && open.meta().zdr
        {
            return Err(
                "zdr_blocked: bugreport/feedback submission from agent is disabled while zero-data-retention is active"
                    .to_owned(),
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn build_bug_with_audit(
        &self,
        config: &Config,
        session_id: Option<&SessionId>,
        source: ReportSource,
        category: BugCategory,
        title: String,
        description: String,
        include_diagnostics: bool,
    ) -> BuiltBug {
        let open_session = session_id.and_then(|sid| self.session(sid));
        let audit_ctx = self.build_audit_context(config, open_session.as_deref());
        let (diagnostics, dropped_logs) = if include_diagnostics {
            let session_diag = open_session
                .as_deref()
                .map(|s| self.collect_session_diag(s));
            let (tools, recent_tools) = open_session
                .as_deref()
                .map(collect_tool_diagnostics)
                .unwrap_or_default();
            let errors = pled_harness_telemetry::get()
                .map(pled_harness_telemetry::Telemetry::errors_snapshot)
                .unwrap_or_default();
            let crashes = crash::read(&Files::in_dir(&self.deps.paths.state_dir));
            let log_paths = [self.deps.paths.daemon_log(), self.deps.paths.client_log()];
            let (logs, dropped) = scrub_log_files(&log_paths, &audit_ctx);
            (
                Some(BugDiagnostics {
                    session: session_diag,
                    tools,
                    recent_tools,
                    errors,
                    crashes,
                    logs,
                }),
                dropped,
            )
        } else {
            (None, 0)
        };
        let app = app_from_version(&self.deps.app_version, Vec::new());
        let report = build_bug_report(
            to_wire_source(source),
            to_wire_bug_category(category),
            title,
            description,
            app,
            system::collect(),
            diagnostics,
        );
        BuiltBug {
            report,
            audit_ctx,
            dropped_logs,
        }
    }

    fn collect_session_diag(&self, session: &Session) -> SessionDiag {
        let meta = session.meta();
        let (provider, model) = self
            .providers()
            .get(&meta.model.provider)
            .and_then(|p| p.telemetry_provider())
            .map_or_else(
                || ("custom".to_owned(), "custom".to_owned()),
                |public_id| (public_id.to_owned(), meta.model.model.clone()),
            );
        let usage = session
            .usage
            .read()
            .map(|u| u.clone())
            .unwrap_or_else(|p| p.into_inner().clone());
        let agent_count = session
            .agents
            .read()
            .map(|a| u32::try_from(a.len()).unwrap_or(u32::MAX))
            .unwrap_or(1);
        let item_count = session
            .main_agent()
            .map(|agent| {
                let len = agent
                    .transcript
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .tail
                    .len();
                u32::try_from(len).unwrap_or(u32::MAX)
            })
            .unwrap_or(0);
        SessionDiag {
            provider,
            model,
            effort: effort_str(meta.effort).to_owned(),
            mode: mode_str(meta.mode).to_owned(),
            zdr: meta.zdr,
            fusion: meta.fusion.is_some(),
            agent_count,
            item_count,
            input_tokens: usage.input,
            output_tokens: usage.output,
            cache_read_tokens: usage.cache_read,
            cache_write_tokens: usage.cache_write,
        }
    }

    fn build_audit_context(&self, config: &Config, session: Option<&Session>) -> AuditContext {
        let mut custom_names = Vec::new();
        for id in config.providers.keys() {
            let is_builtin = self
                .providers()
                .get(id)
                .and_then(|p| p.telemetry_provider())
                .is_some();
            if !is_builtin && id.len() >= 3 {
                custom_names.push(id.clone());
            }
        }
        for name in config.mcp.servers.keys() {
            if name.len() >= 3 {
                custom_names.push(name.clone());
            }
        }

        let mut ctx = AuditContext {
            secrets: self.deps.tasks.redactor().current(),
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
        };

        if let Some(session) = session {
            let meta = session.meta();
            ctx.session_id = Some(session.id.as_str().to_owned());
            ctx.cwd = Some(meta.cwd.to_string_lossy().into_owned());
            let mut paths = Vec::new();
            let mut strict = Vec::new();
            let mut body = Vec::new();
            for p in session.ledger.tracked_paths() {
                paths.push(p.to_string_lossy().into_owned());
            }
            if let Some(name) = meta.name.as_deref() {
                push_excerpts(&mut strict, &mut body, name);
            }
            if let Some(first) = meta.first_prompt.as_deref() {
                push_excerpts(&mut strict, &mut body, first);
            }
            if let Some(main) = session.main_agent() {
                let transcript = main.transcript.lock().unwrap_or_else(|p| p.into_inner());
                for item in transcript.tail.iter().rev() {
                    if strict.len() >= MAX_EXCERPTS && body.len() >= MAX_EXCERPTS {
                        break;
                    }
                    match &item.kind {
                        TranscriptKind::User { text }
                        | TranscriptKind::Assistant { text, .. }
                        | TranscriptKind::Reasoning { text, .. }
                        | TranscriptKind::AgentMessage { text, .. } => {
                            push_excerpts(&mut strict, &mut body, text);
                        }
                        TranscriptKind::BashCommand {
                            command, output, ..
                        } => {
                            push_excerpts(&mut strict, &mut body, command);
                            push_excerpts(&mut strict, &mut body, output);
                        }
                        TranscriptKind::ToolCall {
                            title,
                            intent,
                            preview,
                            ..
                        } => {
                            push_excerpts(&mut strict, &mut body, title);
                            if let Some(intent) = intent.as_deref() {
                                push_excerpts(&mut strict, &mut body, intent);
                            }
                            push_excerpts(&mut strict, &mut body, preview);
                            if let Some((_, arg)) = title.split_once(' ')
                                && arg.len() >= 4
                                && (arg.contains('/') || arg.contains('\\'))
                            {
                                paths.push(arg.trim().to_owned());
                            }
                        }
                        TranscriptKind::Files { files } => {
                            for f in files {
                                if !f.name.is_empty() {
                                    paths.push(f.name.clone());
                                }
                            }
                        }
                        TranscriptKind::Notice { .. }
                        | TranscriptKind::Permission(_)
                        | TranscriptKind::Question { .. }
                        | TranscriptKind::Images { .. } => {}
                    }
                }
            }
            paths.sort();
            paths.dedup();
            paths.truncate(MAX_EXCERPTS);
            ctx.session_paths = paths;
            ctx.session_excerpts_strict = strict;
            ctx.session_excerpts_body = body;
        }
        ctx
    }
}

fn collect_tool_diagnostics(session: &Session) -> (Vec<ToolUse>, Vec<ToolTraceEntry>) {
    let Some(main) = session.main_agent() else {
        return (Vec::new(), Vec::new());
    };
    let mut counts: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let mut recent = Vec::new();
    let transcript = main.transcript.lock().unwrap_or_else(|p| p.into_inner());
    for item in &transcript.tail {
        let TranscriptKind::ToolCall {
            name,
            status,
            duration_ms,
            ..
        } = &item.kind
        else {
            continue;
        };
        let tool_name = match crate::telemetry::tool_class(name) {
            pled_harness_telemetry::ToolClass::Builtin => canonical_tool_name(name),
            pled_harness_telemetry::ToolClass::Mcp => "mcp".to_owned(),
            pled_harness_telemetry::ToolClass::Plugin => "plugin".to_owned(),
        };
        let entry = counts.entry(tool_name.clone()).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        if *status == ToolStatus::Error {
            entry.1 = entry.1.saturating_add(1);
        }
        recent.push(ToolTraceEntry {
            tool: tool_name,
            status: tool_status_str(*status).to_owned(),
            duration_ms: *duration_ms,
        });
    }
    if recent.len() > MAX_RECENT_TOOLS {
        let excess = recent.len() - MAX_RECENT_TOOLS;
        recent.drain(..excess);
    }
    let tools = counts
        .into_iter()
        .take(64)
        .map(|(tool, (calls, failed))| ToolUse {
            tool,
            calls,
            failed,
        })
        .collect();
    (tools, recent)
}

fn push_excerpts(strict: &mut Vec<String>, body: &mut Vec<String>, text: &str) {
    for raw_line in text.lines() {
        let line = raw_line.trim();
        let char_len = line.chars().count();
        if char_len >= MIN_STRICT_EXCERPT_CHARS && strict.len() < MAX_EXCERPTS {
            let chunk: String = line.chars().take(EXCERPT_WINDOW_CHARS).collect();
            if !strict.contains(&chunk) {
                strict.push(chunk);
            }
        }
        if char_len >= MIN_BODY_EXCERPT_CHARS && body.len() < MAX_EXCERPTS {
            let chunk: String = line.chars().take(EXCERPT_WINDOW_CHARS).collect();
            if !body.contains(&chunk) {
                body.push(chunk);
            }
        }
    }
}

fn effort_str(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::XHigh => "xhigh",
        Effort::Max => "max",
    }
}

fn mode_str(mode: Mode) -> &'static str {
    match mode {
        Mode::Build => "build",
        Mode::Auto => "auto",
        Mode::Plan => "plan",
        Mode::Bypass => "bypass",
    }
}

fn tool_status_str(status: ToolStatus) -> &'static str {
    match status {
        ToolStatus::Running => "running",
        ToolStatus::Ok => "ok",
        ToolStatus::Error => "error",
        ToolStatus::Backgrounded => "backgrounded",
        ToolStatus::Denied => "denied",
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
#[path = "reports_tests.rs"]
mod reports_tests;
