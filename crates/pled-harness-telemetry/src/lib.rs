//! Opt-in anonymous telemetry for Pled Harness (`[telemetry] enabled`, off by default), and
//! the separate heartbeat behind pled.sh's "N active today" (`[telemetry] heartbeat`, on by
//! default; see [`heartbeat`]).
//!
//! The daemon counts, per period, which models and tools run and how often they fail,
//! bash runs, error kinds and panic locations; once a period is 24 h old the next trigger
//! (daemon start, a turn ending: no timer) sends one [`pled_harness_telemetry_wire::Report`]
//! with the system type. Never code, prompts, paths, commands, arguments or messages.
//!
//! While telemetry is off nothing is counted, stored or sent: every `record_*` returns on
//! one atomic load. The process-wide instance below is what the daemon's hooks call;
//! [`Telemetry`] is the same thing without the global, for tests.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub use bugreport::{
    app_from_version, build_bug_report, build_feedback, canonical_tool_name, generate_report_id,
};
pub use bugreport_privacy::{
    AuditContext, PrivacyReport, PrivacyViolation, scrub_log_files, verify_bug_report,
    verify_bug_report_preview, verify_bug_report_with_counts, verify_feedback,
};
pub use counters::{Counters, ToolClass};
pub use crash::{HookEnv, install_panic_hook};
pub use pled_harness_telemetry_wire::{
    BugCategory, BugDiagnostics, BugReport, ErrorCount, FeedbackCategory, FeedbackReport,
    ReportReceipt, ReportSource, SessionDiag, ToolTraceEntry, ToolUse,
};
pub use report::AppFacts;
pub use send::SendError;
pub use service::Telemetry;

pub mod bugreport;
pub mod bugreport_privacy;
pub mod counters;
pub mod crash;
pub mod files;
pub mod heartbeat;
pub mod id;
mod privacy_scan;
pub mod report;
pub mod send;
pub mod service;
pub mod system;

#[cfg(test)]
mod heartbeat_tests;
#[cfg(test)]
mod lib_tests;

static GLOBAL: OnceLock<Telemetry> = OnceLock::new();

/// Unix seconds now.
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Creates the process-wide instance (once) and applies `[telemetry]`. When the id
/// cannot be stored telemetry stays off.
pub fn start(
    state_dir: PathBuf,
    app_version: &str,
    config: &pled_harness_types::TelemetryConfig,
    proxy: Option<&str>,
) -> &'static Telemetry {
    let telemetry = GLOBAL.get_or_init(|| Telemetry::new(state_dir, app_version));
    if let Err(err) = telemetry.apply(config, proxy, now_secs()) {
        log::warn!("telemetry stays off: {err}");
    }
    telemetry
}

/// The process-wide instance, once [`start`] ran.
pub fn get() -> Option<&'static Telemetry> {
    GLOBAL.get()
}

/// Whether telemetry is on in this process: the one check every hook starts with.
pub fn is_enabled() -> bool {
    get().is_some_and(Telemetry::is_enabled)
}

/// A turn on `provider`/`model` ended. `builtin` requires a verified built-in
/// route and endpoint; others are reported as `custom`.
pub fn record_turn(provider: &str, model: &str, builtin: bool, failed: bool) {
    if let Some(t) = get() {
        t.record_turn(provider, model, builtin, failed);
    }
}

pub fn record_tool(name: &str, class: ToolClass, failed: bool) {
    if let Some(t) = get() {
        t.record_tool(name, class, failed);
    }
}

pub fn record_bash(failed: bool) {
    if let Some(t) = get() {
        t.record_bash(failed);
    }
}

pub fn record_error(kind: &str) {
    if let Some(t) = get() {
        t.record_error(kind);
    }
}

/// After a turn ended (and at daemon start): persists the counters at most every few
/// minutes and sends the report when its period is due.
pub fn after_turn() {
    if let Some(t) = get() {
        t.save_throttled();
        kick(t);
    }
}

/// Spawns the send when one is due (needs a tokio runtime; without one nothing happens).
pub fn kick(telemetry: &'static Telemetry) {
    if !telemetry.due(now_secs()) {
        return;
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            telemetry.send_if_due(now_secs()).await;
        });
    }
}

/// Something only a person at the keyboard causes happened (a client attached, a turn
/// started): sends the heartbeat when the last one is an hour old. Costs one atomic load
/// while off and one lock when not due; needs a tokio runtime (without one nothing happens).
pub fn heartbeat() {
    let Some(telemetry) = get() else { return };
    if !telemetry.heartbeat().due(now_secs()) {
        return;
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            telemetry.heartbeat().send_if_due(now_secs()).await;
        });
    }
}

/// Writes pending counts to the state file (daemon shutdown).
pub fn flush() {
    if let Some(t) = get() {
        t.flush();
    }
}
