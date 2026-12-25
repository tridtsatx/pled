//! Antigravity loop transport (`agy acp`, ACP client).
//!
//! Sessions with the same stable prompt share a lazy `agy acp` subprocess.
//! `--agent` selects a file at startup, so different prompts need separate
//! processes. Each stops when its last session closes (no idle timers).
//! If the process dies unexpectedly, the next call respawns it and resumes each
//! open session via `session/load`.
//!
//! ## Custom agent & prompts
//! - Stable prompt (`spec.system.stable`) is written as the body of
//!   `<private workspace>/.agents/agents/pled.md` with frontmatter disabling
//!   built-in tools (`tools: []`, `excludeDefaultComponents: true`,
//!   `inheritCustomizations: false`, `mcpServers: [{ name: p }]`). `agy` is
//!   started with `--process-per-session --include-default-customizations=false
//!   --add-dir <private workspace> --agent pled`.
//! - Dynamic prompt (`spec.system.dynamic`) is passed per session via
//!   `session/new` (and `session/load`) `_meta.antigravity.systemPrompt.append`.
//! - Seed (`spec.seed` when not resuming) is prepended to the first user prompt
//!   inside `<context>…</context>`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;
use tokio::sync::{Mutex, RwLock};

use crate::{
    ANTIGRAVITY_ID, LoopTransport, SessionSpec, TransportError, TransportModel, TransportSession,
    TransportStatus,
};

mod agent_file;
mod models;
mod protocol;
mod rpc;
mod rpc_io;
mod session;
mod status;

use agent_file::{AGENT_NAME, write_agent_file};
use models::fold_models;
use protocol::{
    build_initialize_params, build_load_session_params, build_new_session_params,
    parse_config_option_flags, parse_new_session_response,
};
use rpc::RpcProcess;
use session::{AntigravitySession, SessionGuard, SessionState, apply_session_model};
use status::probe_status;

pub(crate) const LOGIN_HINT: &str = "agy acp --login";
pub(crate) const CONTROL_RPC_TIMEOUT: Duration = Duration::from_secs(60);
const CLOSE_RPC_TIMEOUT: Duration = Duration::from_secs(2);
const AUTO_COMPACT_ENV_KEY: &str = "AGY_CLI_AUTO_COMPACT_OVERRIDE";
// Evidence (verified from `agy changelog` v1.5.15 and `agy` binary CLI strings):
// - `agy --help` / `agy acp --help` document no disable flag for auto-compaction.
// - `agy changelog` (1.5.15) specifies `AGY_CLI_AUTO_COMPACT_OVERRIDE` accepts
//   "a token count (`700000`), a `K` or `M` shorthand (`800K`, `0.5M`), or a
//   percentage (`80%`) up to the model's context window", and CLI help text
//   reads `To override, set AGY_CLI_AUTO_COMPACT_OVERRIDE (e.g. 800000, 800K, 80%)`
//   with no `"off"`/`"0"`/`"disable"` sentinel.
// - `"100%"` is therefore the maximum model-independent threshold (full context
//   window), preventing agy's lower default threshold from compacting before
//   Pled Harness triggers its own compaction.
const AUTO_COMPACT_ENV_VALUE: &str = "100%";

/// Configuration for [`AntigravityTransport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AntigravityConfig {
    /// Executable to invoke (default `"agy"`).
    pub command: PathBuf,
    /// Leading arguments before transport flags (default `["acp"]`).
    pub args: Vec<String>,
    /// Pled Harness-owned directory (0700 on Unix) for private agent workspaces.
    pub data_dir: PathBuf,
    /// Additional environment variables passed to the subprocess.
    pub extra_env: Vec<(String, String)>,
}

impl AntigravityConfig {
    /// Default configuration pointing at `agy acp` with the given `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            command: PathBuf::from("agy"),
            args: vec!["acp".to_string()],
            data_dir: data_dir.into(),
            extra_env: Vec::new(),
        }
    }
}

/// Loop transport backed by one shared `agy acp` per active stable prompt.
#[derive(Debug)]
pub struct AntigravityTransport {
    inner: Arc<TransportInner>,
}

impl AntigravityTransport {
    pub fn new(config: AntigravityConfig) -> Self {
        Self {
            inner: Arc::new(TransportInner {
                config,
                slots: StdMutex::new(Vec::new()),
                cached_models: RwLock::new(None),
            }),
        }
    }
}

struct ProcessSlot {
    stable: String,
    process: Mutex<Option<Arc<RpcProcess>>>,
}

#[derive(Debug)]
struct TransportInner {
    config: AntigravityConfig,
    // Only opens, probes and live sessions own a slot, never the registry.
    slots: StdMutex<Vec<Weak<ProcessSlot>>>,
    cached_models: RwLock<Option<Vec<TransportModel>>>,
}

impl TransportInner {
    fn slot(&self, stable: Option<String>) -> Arc<ProcessSlot> {
        let mut slots = lock_unpoison(&self.slots);
        slots.retain(|slot| slot.strong_count() != 0);
        // A catalog probe can use any agent; it never sends a user prompt.
        if let Some(slot) = slots
            .iter()
            .filter_map(Weak::upgrade)
            .find(|slot| stable.as_ref().is_none_or(|want| *want == slot.stable))
        {
            return slot;
        }
        let slot = Arc::new(ProcessSlot {
            stable: stable.unwrap_or_default(),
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
}

fn build_spawn_args(base_args: &[String], workspace: &Path) -> Vec<String> {
    let mut args = base_args.to_vec();
    // Single-process `agy acp` shares one MCP server name table across sessions:
    // concurrent sessions with distinct `mcp-bridge --socket` paths get renamed
    // to `p_<8hex>` or cross-routed to the first session's socket.
    if !args
        .iter()
        .any(|a| a == "--process-per-session" || a.starts_with("--process-per-session="))
    {
        args.push("--process-per-session".to_string());
    }
    // Go's `flag` package requires `=false` for false booleans; omit built-in
    // agy skills/plugins (swarm, automation, etc.) from Pled's managed agent.
    if !args.iter().any(|a| {
        a == "--include-default-customizations"
            || a.starts_with("--include-default-customizations=")
    }) {
        args.push("--include-default-customizations=false".to_string());
    }
    args.push("--add-dir".to_string());
    args.push(crate::launcher::cli_path(workspace));
    args.push("--agent".to_string());
    args.push(AGENT_NAME.to_string());
    args
}

impl ProcessSlot {
    async fn ensure_process(
        &self,
        config: &AntigravityConfig,
    ) -> Result<Arc<RpcProcess>, TransportError> {
        let mut process = self.process.lock().await;
        if let Some(existing) = process.as_ref()
            && existing.is_alive()
        {
            return Ok(Arc::clone(existing));
        }

        let workspace = write_agent_file(&config.data_dir, &self.stable)?;
        let args = build_spawn_args(&config.args, workspace.path());
        let proc = RpcProcess::spawn(
            &config.command,
            &args,
            workspace,
            &[(AUTO_COMPACT_ENV_KEY, AUTO_COMPACT_ENV_VALUE)],
            &config.extra_env,
        )?;

        if let Err(err) = proc
            .request(
                "initialize",
                build_initialize_params(),
                Some(CONTROL_RPC_TIMEOUT),
            )
            .await
        {
            proc.shutdown().await;
            return Err(err.into_transport_error(LOGIN_HINT));
        }

        *process = Some(Arc::clone(&proc));
        Ok(proc)
    }

    async fn release(self: Arc<Self>) {
        // Exactly one concurrent closer wins. A new open either already holds
        // this slot or can no longer upgrade its weak reference.
        if let Some(mut slot) = Arc::into_inner(self)
            && let Some(proc) = slot.process.get_mut().take()
        {
            proc.shutdown().await;
        }
    }
}

impl Drop for ProcessSlot {
    fn drop(&mut self) {
        // Cancellation or drop outside a runtime, possibly with a turn stream alive.
        if let Some(proc) = self.process.get_mut() {
            proc.kill_now_sync();
        }
    }
}

#[async_trait]
impl LoopTransport for AntigravityTransport {
    fn id(&self) -> &str {
        ANTIGRAVITY_ID
    }

    async fn status(&self) -> TransportStatus {
        probe_status(&self.inner.config).await
    }

    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        if let Some(cached) = self.inner.cached_models().await {
            return Ok(cached);
        }

        let slot = self.inner.slot(None);
        let proc = slot.ensure_process(&self.inner.config).await?;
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

        let parsed = match parse_new_session_response(&resp) {
            Ok(parsed) => parsed,
            Err(err) => {
                guard.cleanup_now().await;
                return Err(err);
            }
        };
        guard.session_id = Some(parsed.session_id);

        let folded = fold_models(&parsed.available_models, parsed.current_model_id.as_deref());
        self.inner.set_cached_models(folded.clone()).await;

        // Close the probe session and shut down `agy acp` if no real session is open.
        guard.cleanup_now().await;

        Ok(folded)
    }

    async fn open(
        &self,
        mut spec: SessionSpec,
    ) -> Result<Box<dyn TransportSession>, TransportError> {
        let slot = self
            .inner
            .slot(Some(std::mem::take(&mut spec.system.stable)));
        let proc = slot.ensure_process(&self.inner.config).await?;
        let mut guard = SessionGuard::new(slot, Arc::clone(&proc));

        let (session_id, current_model_id, has_model_cfg, has_thought_cfg) =
            if let Some(resume_id) = spec.resume.as_deref() {
                let params = build_load_session_params(resume_id, &spec);
                let resp = match proc
                    .request("session/load", params, Some(CONTROL_RPC_TIMEOUT))
                    .await
                {
                    Ok(resp) => resp,
                    Err(err) => {
                        guard.cleanup_now().await;
                        return Err(err.into_transport_error(LOGIN_HINT));
                    }
                };
                guard.session_id = Some(resume_id.to_string());
                let (has_model, has_thought) = parse_config_option_flags(&resp);
                (resume_id.to_string(), None, has_model, has_thought)
            } else {
                let params = build_new_session_params(&spec);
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
                let parsed = match parse_new_session_response(&resp) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        guard.cleanup_now().await;
                        return Err(err);
                    }
                };
                guard.session_id = Some(parsed.session_id.clone());
                if !parsed.available_models.is_empty() {
                    let folded =
                        fold_models(&parsed.available_models, parsed.current_model_id.as_deref());
                    self.inner.set_cached_models(folded).await;
                }
                (
                    parsed.session_id,
                    parsed.current_model_id,
                    parsed.has_model_config_option,
                    parsed.has_thought_level_config_option,
                )
            };

        proc.set_session_allowed_tools(&session_id, spec.mcp.tools.clone());

        if !spec.model.is_empty() {
            let catalog = self.inner.cached_models().await;
            if let Err(err) = apply_session_model(
                &proc,
                &session_id,
                &spec.model,
                spec.effort,
                current_model_id.as_deref(),
                catalog.as_deref(),
                has_model_cfg,
                has_thought_cfg,
            )
            .await
            {
                guard.cleanup_now().await;
                return Err(err);
            }
        }

        let pending_seed = if spec.resume.is_none() {
            spec.seed.clone().filter(|s| !s.is_empty())
        } else {
            None
        };

        let session = AntigravitySession::new(
            Arc::clone(&self.inner),
            session_id,
            SessionState {
                spec,
                guard,
                pending_seed,
                has_model_config_option: has_model_cfg,
                has_thought_level_config_option: has_thought_cfg,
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
