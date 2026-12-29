//! Construction and hot-reload of built-in loop transports (`claude-sub`, `antigravity`).

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use pled_harness_transport::antigravity::{AntigravityConfig, AntigravityTransport};
use pled_harness_transport::claude::{ClaudeConfig, ClaudeTransport};
use pled_harness_transport::{ANTIGRAVITY_ID, CLAUDE_ID, EvictObserver};
use pled_harness_types::{AntigravityTransportConfig, ClaudeTransportConfig, TransportsConfig};

use crate::{Provider, ReloadReport, TransportProvider};

pub(crate) fn is_transport_id(id: &str) -> bool {
    matches!(id, CLAUDE_ID | ANTIGRAVITY_ID)
}

fn evict_forwarder(evicted_slot: Arc<RwLock<Option<EvictObserver>>>) -> EvictObserver {
    Arc::new(move |notice| {
        let listener = evicted_slot
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(cb) = listener {
            cb(notice);
        }
    })
}

pub(crate) fn build_claude_provider(
    cfg: &ClaudeTransportConfig,
    runtime_dir: PathBuf,
    evicted_slot: Arc<RwLock<Option<EvictObserver>>>,
) -> Arc<dyn Provider> {
    let command = if cfg.command.trim().is_empty() {
        PathBuf::from("claude")
    } else {
        PathBuf::from(cfg.command.trim())
    };
    let forwarder = evict_forwarder(evicted_slot);
    let claude_cfg = ClaudeConfig {
        command,
        max_live: cfg.max_live.max(1),
        runtime_dir: runtime_dir.join("claude"),
        // Allow interactive permission prompts to wait up to an hour without
        // Claude Code timing out the MCP tool call prematurely.
        extra_env: vec![("MCP_TOOL_TIMEOUT".to_string(), "3600000".to_string())],
    };
    Arc::new(TransportProvider::new(Arc::new(ClaudeTransport::new(
        claude_cfg,
        Some(forwarder),
    ))))
}

pub(crate) fn build_antigravity_provider(
    cfg: &AntigravityTransportConfig,
    data_dir: PathBuf,
    evicted_slot: Arc<RwLock<Option<EvictObserver>>>,
) -> Arc<dyn Provider> {
    let command = if cfg.command.trim().is_empty() {
        PathBuf::from("agy")
    } else {
        PathBuf::from(cfg.command.trim())
    };
    let forwarder = evict_forwarder(evicted_slot);
    let agy_cfg = AntigravityConfig {
        command,
        args: cfg.args.clone(),
        data_dir: data_dir.join(pled_harness_config::paths::ANTIGRAVITY_DIR_NAME),
        extra_env: Vec::new(),
        max_live: cfg.max_live.max(1),
        process_mode: cfg.process_mode,
        mcp_transport: cfg.mcp_transport,
        cli_dir_name: cfg.cli_dir_name.clone(),
        mcp_tool_timeout_secs: cfg.mcp_tool_timeout_secs,
        evict_observer: Some(forwarder),
    };
    Arc::new(TransportProvider::new(Arc::new(AntigravityTransport::new(
        agy_cfg,
    ))))
}

/// Sync both loop transports during [`crate::ProviderRegistry::reload`],
/// rebuilding only those whose config changed (or that are not yet registered).
#[allow(clippy::too_many_arguments)]
pub(crate) fn reload_loop_transports(
    old: &TransportsConfig,
    next: &TransportsConfig,
    runtime_dir: PathBuf,
    data_dir: PathBuf,
    evicted_slot: Arc<RwLock<Option<EvictObserver>>>,
    has_provider: impl Fn(&str) -> bool,
    is_pinned: impl Fn(&str) -> bool,
    mut install: impl FnMut(Arc<dyn Provider>),
    mut invalidate_cache: impl FnMut(&str),
    report: &mut ReloadReport,
) {
    let claude_present = has_provider(CLAUDE_ID);
    let claude_changed = old.claude != next.claude;
    if !claude_changed && claude_present {
        report.unchanged.push(CLAUDE_ID.to_string());
    } else if claude_changed || !is_pinned(CLAUDE_ID) {
        install(build_claude_provider(
            &next.claude,
            runtime_dir,
            Arc::clone(&evicted_slot),
        ));
        invalidate_cache(CLAUDE_ID);
        if claude_present {
            report.rebuilt.push(CLAUDE_ID.to_string());
        } else {
            report.added.push(CLAUDE_ID.to_string());
        }
    }

    let agy_present = has_provider(ANTIGRAVITY_ID);
    let agy_changed = old.antigravity != next.antigravity;
    if !agy_changed && agy_present {
        report.unchanged.push(ANTIGRAVITY_ID.to_string());
    } else if agy_changed || !is_pinned(ANTIGRAVITY_ID) {
        install(build_antigravity_provider(
            &next.antigravity,
            data_dir,
            evicted_slot,
        ));
        invalidate_cache(ANTIGRAVITY_ID);
        if agy_present {
            report.rebuilt.push(ANTIGRAVITY_ID.to_string());
        } else {
            report.added.push(ANTIGRAVITY_ID.to_string());
        }
    }
}
