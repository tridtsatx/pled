//! Claude Code loop transport (`claude -p` stream-json).
//!
//! Drives the official `claude` CLI in non-interactive `stream-json` mode with
//! Pled Harness's system prompt and MCP tools, maintaining a shared LRU process pool
//! across sessions without idle timers.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use crate::{
    CLAUDE_ID, EvictObserver, LoopTransport, SessionSpec, TransportError, TransportModel,
    TransportSession, TransportStatus,
};

mod control;
mod events;
mod framing;
mod guards;
mod launch;
mod models;
mod pool;
mod pool_state;
mod session;
mod status;
mod wire;

#[cfg(test)]
mod claude_tests;

/// Default maximum number of live Claude Code CLI processes kept warm across
/// all sessions of one [`ClaudeTransport`].
pub const DEFAULT_MAX_LIVE: usize = 2;

/// Built-in Claude Code tool kept enabled when [`SessionSpec::native_web_search`] is `true`.
pub const NATIVE_WEB_SEARCH_TOOL: &str = "WebSearch";

/// Configuration for [`ClaudeTransport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeConfig {
    /// Path or name of the `claude` CLI binary (default: `"claude"`).
    pub command: PathBuf,
    /// Soft LRU cap on simultaneously live CLI processes (default: `2`).
    pub max_live: usize,
    /// Directory where per-session system-prompt and MCP-config files are
    /// written (created with mode `0700` on Unix).
    pub runtime_dir: PathBuf,
    /// Additional environment variables applied to spawned CLI processes.
    pub extra_env: Vec<(String, String)>,
}

impl Default for ClaudeConfig {
    fn default() -> Self {
        Self {
            command: PathBuf::from("claude"),
            max_live: DEFAULT_MAX_LIVE,
            runtime_dir: std::env::temp_dir().join("pled-claude-runtime"),
            extra_env: Vec::new(),
        }
    }
}

/// [`LoopTransport`] implementation backed by the official Claude Code CLI.
pub struct ClaudeTransport {
    pool: Arc<pool::ProcessPool>,
}

impl ClaudeTransport {
    /// Create a new Claude Code transport with an optional LRU eviction observer.
    pub fn new(config: ClaudeConfig, on_evict: Option<EvictObserver>) -> Self {
        Self {
            pool: Arc::new(pool::ProcessPool::new(config, on_evict)),
        }
    }
}

#[async_trait]
impl LoopTransport for ClaudeTransport {
    fn id(&self) -> &str {
        CLAUDE_ID
    }

    async fn status(&self) -> TransportStatus {
        let cfg = self.pool.config();
        status::probe_status(&cfg.command, &cfg.extra_env).await
    }

    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        Ok(models::static_models())
    }

    fn static_models(&self) -> Vec<TransportModel> {
        models::static_models()
    }

    fn native_web_search_tool(&self) -> Option<&'static str> {
        Some(NATIVE_WEB_SEARCH_TOOL)
    }

    async fn open(&self, spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError> {
        if spec.fork_from.is_some() {
            return Err(TransportError::Unsupported(
                "claude transport does not support native session/fork",
            ));
        }
        let key = self.pool.register(spec);
        Ok(Box::new(session::ClaudeSession::new(
            Arc::clone(&self.pool),
            key,
        )))
    }
}
