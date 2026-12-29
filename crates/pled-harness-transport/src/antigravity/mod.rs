//! Antigravity loop transport (`agy acp`, ACP client).
//!
//! Supports single-process Streamable HTTP MCP (`agy >= 1.5.26`) and automatic
//! fallback to `--process-per-session` with an LRU `SessionPool` (`max_live`),
//! isolated `--cli_dir_name`, `session/resume`, native `session/fork`,
//! non-blocking `TurnInbox`, live `ContextWindow`, and mid-turn steering.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{AntigravityMcpTransport, AntigravityProcessMode};
use serde_json::json;
use tokio::sync::{Mutex, RwLock};

use crate::{
    ANTIGRAVITY_ID, EvictObserver, LoopTransport, SessionSpec, TransportError, TransportModel,
    TransportSession, TransportStatus,
};

mod agent_file;
mod args;
mod events;
mod inbox;
mod models;
mod pool;
mod protocol;
mod rpc;
mod rpc_io;
mod rpc_types;
mod session;
mod slot;
mod status;
mod stream;
mod usage;

use agent_file::spawn_orphan_cleanup;
use args::AgyVersion;
use models::{fetch_cli_models, fold_models};
use pool::{PoolMode, SessionPool};
use protocol::{build_fork_session_params, build_new_session_params, parse_session_open_response};
use session::{
    AntigravitySession, SessionGuard, SessionState, apply_session_model, ensure_catalog_if_needed,
    resume_or_load_session,
};
use slot::ProcessSlot;
use status::probe_status;

pub(crate) const LOGIN_HINT: &str = "agy login";
/// Built-in Antigravity tool kept enabled when [`SessionSpec::native_web_search`] is `true`.
pub const NATIVE_WEB_SEARCH_TOOL: &str = "search_web";
pub(crate) const CONTROL_RPC_TIMEOUT: Duration = Duration::from_secs(60);
const CLOSE_RPC_TIMEOUT: Duration = Duration::from_secs(2);
const AUTO_COMPACT_ENV_KEY: &str = "AGY_CLI_AUTO_COMPACT_OVERRIDE";
const AUTO_COMPACT_ENV_VALUE: &str = "100%";

/// Configuration for [`AntigravityTransport`].
#[derive(Clone)]
pub struct AntigravityConfig {
    /// Executable to invoke (default `"agy"`).
    pub command: PathBuf,
    /// Leading arguments before transport flags (default `["acp"]`).
    pub args: Vec<String>,
    /// Pled Harness-owned directory (0700 on Unix) for private agent workspaces.
    pub data_dir: PathBuf,
    /// Additional environment variables passed to the subprocess.
    pub extra_env: Vec<(String, String)>,
    /// Maximum warm workers (per-session) or process slots (single-process). Default `2`.
    pub max_live: usize,
    /// Process mode (`auto`, `single`, `per-session`).
    pub process_mode: AntigravityProcessMode,
    /// MCP transport preference (`auto`, `http`, `stdio`).
    pub mcp_transport: AntigravityMcpTransport,
    /// Subdirectory under `~/.gemini/antigravity-cli/` isolating `settings.json` and logs.
    pub cli_dir_name: String,
    /// Timeout in seconds for MCP tool calls (default `3600`).
    pub mcp_tool_timeout_secs: u32,
    /// Observer notified when an idle session is evicted under `max_live`.
    pub evict_observer: Option<EvictObserver>,
}

impl std::fmt::Debug for AntigravityConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AntigravityConfig")
            .field("command", &self.command)
            .field("args", &self.args)
            .field("data_dir", &self.data_dir)
            .field("extra_env", &self.extra_env)
            .field("max_live", &self.max_live)
            .field("process_mode", &self.process_mode)
            .field("mcp_transport", &self.mcp_transport)
            .field("cli_dir_name", &self.cli_dir_name)
            .field("mcp_tool_timeout_secs", &self.mcp_tool_timeout_secs)
            .field("evict_observer", &self.evict_observer.is_some())
            .finish()
    }
}

impl AntigravityConfig {
    /// Default configuration pointing at `agy acp` with the given `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            command: PathBuf::from("agy"),
            args: vec!["acp".to_string()],
            data_dir: data_dir.into(),
            extra_env: Vec::new(),
            max_live: 2,
            process_mode: AntigravityProcessMode::Auto,
            mcp_transport: AntigravityMcpTransport::Auto,
            cli_dir_name: pled_harness_types::DEFAULT_ANTIGRAVITY_CLI_DIR_NAME.to_string(),
            mcp_tool_timeout_secs: pled_harness_types::DEFAULT_ANTIGRAVITY_MCP_TOOL_TIMEOUT_SECS,
            evict_observer: None,
        }
    }
}

/// Loop transport backed by `agy acp`.
#[derive(Debug)]
pub struct AntigravityTransport {
    inner: Arc<TransportInner>,
}

impl AntigravityTransport {
    pub fn new(config: AntigravityConfig) -> Self {
        let pool = Arc::new(SessionPool::new(config.evict_observer.clone()));
        Self {
            inner: Arc::new(TransportInner {
                config,
                slots: StdMutex::new(Vec::new()),
                cached_models: RwLock::new(None),
                detected_version: StdMutex::new(None),
                pool,
                cleanup_started: AtomicBool::new(false),
            }),
        }
    }
}

#[derive(Debug)]
pub(super) struct TransportInner {
    pub(super) config: AntigravityConfig,
    slots: StdMutex<Vec<Weak<ProcessSlot>>>,
    cached_models: RwLock<Option<Vec<TransportModel>>>,
    detected_version: StdMutex<Option<AgyVersion>>,
    pub(super) pool: Arc<SessionPool>,
    cleanup_started: AtomicBool,
}

impl TransportInner {
    pub(super) fn slot(&self, key: Option<(String, bool)>) -> Arc<ProcessSlot> {
        let mut slots = lock_unpoison(&self.slots);
        slots.retain(|slot| slot.strong_count() != 0);
        if let Some(slot) = slots.iter().filter_map(Weak::upgrade).find(|slot| {
            key.as_ref().is_none_or(|(stable, nws)| {
                slot.stable == *stable && slot.native_web_search == *nws
            })
        }) {
            return slot;
        }
        let (stable, native_web_search) = key.unwrap_or_default();
        let slot = Arc::new(ProcessSlot {
            stable,
            native_web_search,
            process: Mutex::new(None),
        });
        slots.push(Arc::downgrade(&slot));
        slot
    }

    pub(crate) async fn cached_models(&self) -> Option<Vec<TransportModel>> {
        self.cached_models.read().await.clone()
    }

    pub(crate) async fn set_cached_models(&self, models: Vec<TransportModel>) {
        if !models.is_empty() {
            *self.cached_models.write().await = Some(models);
        }
    }

    pub(super) fn detected_version(&self) -> Option<AgyVersion> {
        *lock_unpoison(&self.detected_version)
    }

    pub(super) fn set_detected_version(&self, ver: Option<AgyVersion>) {
        if ver.is_some() {
            *lock_unpoison(&self.detected_version) = ver;
        }
    }

    pub(super) fn maybe_cleanup_orphans(&self) {
        if !self.cleanup_started.swap(true, Ordering::AcqRel) {
            spawn_orphan_cleanup(self.config.data_dir.clone());
        }
    }

    fn choose_process_and_mcp(&self, spec: &SessionSpec) -> (bool, bool) {
        let has_http = spec.mcp.http.is_some();
        let want_http = match self.config.mcp_transport {
            AntigravityMcpTransport::Auto => has_http,
            AntigravityMcpTransport::Http => has_http,
            AntigravityMcpTransport::Stdio => false,
        };
        let ver_supports_single = self
            .detected_version()
            .is_some_and(AgyVersion::supports_single_process_http_mcp);
        let use_per_session = match self.config.process_mode {
            AntigravityProcessMode::Auto => !(ver_supports_single && want_http),
            AntigravityProcessMode::Single => false,
            AntigravityProcessMode::PerSession => true,
        };
        (use_per_session, want_http)
    }
}

#[async_trait]
impl LoopTransport for AntigravityTransport {
    fn id(&self) -> &str {
        ANTIGRAVITY_ID
    }

    async fn status(&self) -> TransportStatus {
        let (st, ver) = probe_status(&self.inner.config).await;
        self.inner.set_detected_version(ver);
        st
    }

    async fn fetch_rate_limits(&self) -> Result<Option<Vec<crate::RateWindow>>, TransportError> {
        usage::fetch_usage(&self.inner.config).await
    }

    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        // Never short-circuit on cached_models: CatalogCache owns TTL & RefreshModels.
        if let Ok(Some(cli_models)) = fetch_cli_models(&self.inner.config).await {
            self.inner.set_cached_models(cli_models.clone()).await;
            return Ok(cli_models);
        }

        let slot = self.inner.slot(None);
        let proc = slot.ensure_process(&self.inner, true, false).await?;
        let mut guard = SessionGuard::new(slot, Arc::clone(&proc));
        let resp = match proc
            .request(
                "session/new",
                json!({
                    "cwd": crate::launcher::cli_path(proc.workspace.path()),
                    "mcpServers": [],
                }),
                Some(CONTROL_RPC_TIMEOUT),
            )
            .await
        {
            Ok(resp) => resp,
            Err(err) => {
                guard.cleanup_now().await;
                return Err(err.into_transport_error(LOGIN_HINT));
            }
        };

        let parsed = match parse_session_open_response(&resp, None) {
            Ok(parsed) => parsed,
            Err(err) => {
                guard.cleanup_now().await;
                return Err(err);
            }
        };
        guard.session_id = Some(parsed.session_id);

        let folded = fold_models(&parsed.available_models, parsed.current_model_id.as_deref());
        self.inner.set_cached_models(folded.clone()).await;
        guard.cleanup_now().await;
        Ok(folded)
    }

    fn native_web_search_tool(&self) -> Option<&'static str> {
        Some(NATIVE_WEB_SEARCH_TOOL)
    }

    async fn open(&self, spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError> {
        if spec.resume.is_some() && spec.fork_from.is_some() {
            return Err(TransportError::Protocol(
                "SessionSpec.resume and SessionSpec.fork_from are mutually exclusive".to_string(),
            ));
        }

        let (use_per_session, want_http) = self.inner.choose_process_and_mcp(&spec);
        let pool_mode = if use_per_session {
            PoolMode::PerSession
        } else {
            PoolMode::SingleProcess
        };
        let local_id = self.inner.pool.alloc_id();
        let victims = self
            .inner
            .pool
            .before_open(local_id, pool_mode, self.inner.config.max_live);
        self.inner.pool.run_evictions(victims).await;

        let slot = self
            .inner
            .slot(Some((spec.system.stable.clone(), spec.native_web_search)));
        let proc = slot
            .ensure_process(&self.inner, use_per_session, want_http)
            .await?;
        let effective_http = want_http && proc.capabilities().mcp_http;
        let effective_pool_mode = if use_per_session || !effective_http {
            PoolMode::PerSession
        } else {
            PoolMode::SingleProcess
        };
        let mut guard = SessionGuard::new(slot, Arc::clone(&proc));

        let parsed = if let Some(parent_id) = spec.fork_from.as_deref() {
            if !proc.capabilities().fork_session {
                guard.cleanup_now().await;
                return Err(TransportError::Unsupported("session/fork"));
            }
            let params = build_fork_session_params(parent_id, &spec, effective_http);
            let resp = match proc
                .request("session/fork", params, Some(CONTROL_RPC_TIMEOUT))
                .await
            {
                Ok(resp) => resp,
                Err(err) => {
                    guard.cleanup_now().await;
                    return Err(err.into_transport_error(LOGIN_HINT));
                }
            };
            let parsed = match parse_session_open_response(&resp, None) {
                Ok(p) => p,
                Err(err) => {
                    guard.cleanup_now().await;
                    return Err(err);
                }
            };
            if parsed.session_id == parent_id {
                guard.cleanup_now().await;
                return Err(TransportError::Protocol(
                    "session/fork returned parent sessionId".to_string(),
                ));
            }
            guard.session_id = Some(parsed.session_id.clone());
            parsed
        } else if let Some(resume_id) = spec.resume.as_deref() {
            match resume_or_load_session(&proc, resume_id, &spec, effective_http).await {
                Ok(p) => {
                    guard.session_id = Some(resume_id.to_string());
                    p
                }
                Err(err) => {
                    guard.cleanup_now().await;
                    return Err(err);
                }
            }
        } else {
            let params = build_new_session_params(&spec, effective_http);
            let resp = match proc
                .request("session/new", params, Some(CONTROL_RPC_TIMEOUT))
                .await
            {
                Ok(resp) => resp,
                Err(err) => {
                    guard.cleanup_now().await;
                    return Err(err.into_transport_error(LOGIN_HINT));
                }
            };
            match parse_session_open_response(&resp, None) {
                Ok(p) => {
                    guard.session_id = Some(p.session_id.clone());
                    p
                }
                Err(err) => {
                    guard.cleanup_now().await;
                    return Err(err);
                }
            }
        };

        if !parsed.available_models.is_empty() {
            let folded = fold_models(&parsed.available_models, parsed.current_model_id.as_deref());
            self.inner.set_cached_models(folded).await;
        }
        proc.set_session_allowed_tools(
            &parsed.session_id,
            spec.mcp.tools.clone(),
            spec.native_web_search,
        );

        if !spec.model.is_empty() {
            let catalog = ensure_catalog_if_needed(&self.inner, spec.effort.is_some()).await;
            if let Err(err) = apply_session_model(
                &proc,
                &parsed.session_id,
                &spec.model,
                spec.effort,
                parsed.current_model_id.as_deref(),
                catalog.as_deref(),
                parsed.has_model_config_option,
                parsed.has_thought_level_config_option,
            )
            .await
            {
                guard.cleanup_now().await;
                return Err(err);
            }
        }

        let pending_seed = if spec.resume.is_none() && spec.fork_from.is_none() {
            spec.seed.clone().filter(|s| !s.is_empty())
        } else {
            None
        };

        let session = AntigravitySession::new(
            Arc::clone(&self.inner),
            local_id,
            effective_pool_mode,
            parsed.session_id,
            SessionState {
                spec,
                guard,
                pending_seed,
                has_model_config_option: parsed.has_model_config_option,
                has_thought_level_config_option: parsed.has_thought_level_config_option,
                use_http_mcp: want_http,
                closed: false,
            },
        );
        Ok(Box::new(session))
    }
}

pub(crate) fn lock_unpoison<T>(mutex: &StdMutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
