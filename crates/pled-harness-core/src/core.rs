//! `Core`: the daemon-facing API.

mod auth_devin;
pub(crate) mod auth_handlers;
mod close;
pub(crate) mod disk;
mod dispatch;
pub(crate) mod evict;
pub(crate) mod global;
mod leases;
pub(crate) mod mcp_cli;
pub(crate) mod memory_ops;
mod messages;
pub mod network;
pub(crate) mod open;
pub(crate) mod process_stats;
pub(crate) mod reset_credits;
pub(crate) mod router;
mod schedule;
pub(crate) mod sessions;
pub(crate) mod skills;
pub(crate) mod stats;
pub(crate) mod telemetry;
pub(crate) mod transport_status;
pub(crate) mod update;

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, RwLock};

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_store::Store;
use pled_harness_tools::{Tool, ToolRegistry};
use pled_harness_types::{Attach, Config, Event, SessionId, SessionSnapshot, TaskId};
use tokio::sync::broadcast;

use crate::CoreError;
use crate::session::Session;
use leases::SessionLeases;
pub use leases::{IdleWatch, LeaseKind, SessionLease};
pub(crate) use messages::user_message_fingerprint;
use messages::{SessionUserMessageIds, warm_message_admissions};

/// Everything the core needs, built by the daemon.
pub struct CoreDeps {
    pub config: Arc<Config>,
    pub paths: Paths,
    pub providers: Arc<ProviderRegistry>,
    /// Built-in tools; MCP tools are appended per session from `mcp`.
    pub tools: ToolRegistry,
    pub tasks: Arc<TaskManager>,
    pub mcp: Arc<McpPool>,
    pub plugins: Arc<pled_harness_plugin::PluginHost>,
    /// Reads plugin marketplaces and installs from them.
    pub marketplace: Arc<pled_harness_plugin::marketplace::Marketplace>,
    pub store: Store,
    /// Shown in the rail anchor and in `SessionMeta` logs.
    pub app_version: String,
    pub skills: Arc<pled_harness_skills::SkillRegistry>,
}

pub struct Core {
    /// Chosen at daemon startup, never replaced by a config reload.
    pub network: network::NetworkMode,
    pub(crate) deps: CoreDeps,
    /// Live provider registry; replaced by `reload_config` (new sessions use it).
    pub(crate) providers: RwLock<Arc<ProviderRegistry>>,
    pub(crate) config: RwLock<Arc<Config>>,
    pub(crate) auth_driver: RwLock<Arc<dyn crate::auth::AuthDriver>>,
    /// Monotonic ID for in-flight OAuth login tasks so completion only clears its own slot.
    pub(crate) next_login_id: AtomicU64,
    /// In-flight OAuth login tasks keyed by canonical provider ID (single-flight per provider).
    /// Cap: at most one entry per catalog OAuth provider; removed on completion or cancel.
    pub(crate) active_logins: tokio::sync::Mutex<BTreeMap<String, auth_handlers::ActiveLogin>>,
    /// The memory job (model download, index rebuild) and how the last one ended.
    pub(crate) memory_slot: std::sync::Mutex<memory_ops::MemorySlot>,
    pub(crate) sessions: RwLock<BTreeMap<SessionId, Arc<Session>>>,
    session_locks: RwLock<BTreeMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    leases: SessionLeases,
    pub(crate) closing: AtomicBool,
    pub(crate) idempotent_sessions: RwLock<BTreeMap<SessionId, SessionId>>,
    pub(crate) user_message_ids: tokio::sync::RwLock<BTreeMap<SessionId, SessionUserMessageIds>>,
    pub(crate) self_weak: std::sync::OnceLock<std::sync::Weak<Core>>,
    /// Routes `TaskEvent`s to the owning session (injections + UI events).
    pub(crate) task_router: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    pub(crate) task_tombstones: std::sync::Mutex<HashSet<TaskId>>,
    pub(crate) cached_mcp_tools: std::sync::Mutex<Option<Vec<Arc<dyn Tool>>>>,
    /// Events that belong to the daemon rather than to a session (login progress,
    /// credential changes). A client sees them without attaching to a session.
    pub(crate) global_events: crate::transcript::EventSink,
    /// When `evict_idle_sessions` first saw each session idle (cap = live sessions,
    /// pruned on every call; owner = `core/evict.rs`).
    pub(crate) idle_since: std::sync::Mutex<BTreeMap<SessionId, std::time::Instant>>,
    /// Pinged when a session's status changes (turn start/end, permission or
    /// question asked or answered): the daemon re-plans its idle housekeeping
    /// instead of polling. One stored permit at most, nothing to cap.
    pub(crate) activity: tokio::sync::Notify,
    /// How long session opens take, and how many history pages were served.
    /// Atomics updated on the path that does the work — nothing polls them.
    resume_hist: pled_harness_types::LatencyHist,
    history_pages: AtomicU64,
    /// One held lease per live session, keeping that session's share of the tool
    /// memory ceiling. The lease is the ownership: dropping it ends the
    /// division, so there is no "close" call to forget on an error path.
    memory_leases: RwLock<BTreeMap<SessionId, pled_harness_exec::memlimit::SessionLease>>,
    /// Sessions the startup cron restore reopened without recovering their
    /// interrupted turns; the first client open runs that recovery. Cap:
    /// `open::MAX_SCHEDULED_SESSIONS` (only the restore inserts); owner:
    /// `core/open.rs`, which removes an entry whenever recovery runs.
    pub(crate) deferred_recovery: std::sync::Mutex<HashSet<SessionId>>,
    /// Last external-CLI transport probe (owner: `core/transport_status.rs`).
    pub(crate) transport_statuses: std::sync::Mutex<transport_status::TransportStatusCache>,
    /// Single-flight flag for the background transport probe.
    pub(crate) transport_probe_running: AtomicBool,
    /// Release detection and self-update (owner: `core/update.rs`).
    pub(crate) update: update::UpdateService,
    /// Live `[sandbox]` config, consent store and host facts of every session's policy.
    pub(crate) sandbox: Arc<crate::sandbox::SandboxCtl>,
}

impl Core {
    /// Build the core and start the task-event router.
    pub async fn new(deps: CoreDeps) -> Arc<Core> {
        Self::with_network(deps, network::NetworkMode::Online).await
    }

    pub async fn with_network(mut deps: CoreDeps, network: network::NetworkMode) -> Arc<Core> {
        if !network.online() {
            network::isolate(Arc::make_mut(&mut deps.config));
        }
        let rx = deps.tasks.subscribe();
        let providers = RwLock::new(deps.providers.clone());
        let config = RwLock::new(deps.config.clone());
        let auth_driver: RwLock<Arc<dyn crate::auth::AuthDriver>> =
            RwLock::new(Arc::new(crate::auth::DefaultAuthDriver));
        let user_message_ids = warm_message_admissions(&deps.store).await;
        let sandbox = crate::sandbox::SandboxCtl::new(&deps.paths, &deps.config.sandbox);
        let core = Arc::new(Core {
            network,
            deps,
            providers,
            config,
            auth_driver,
            next_login_id: AtomicU64::new(1),
            active_logins: tokio::sync::Mutex::new(BTreeMap::new()),
            memory_slot: std::sync::Mutex::new(memory_ops::MemorySlot::default()),
            sessions: RwLock::new(BTreeMap::new()),
            session_locks: RwLock::new(BTreeMap::new()),
            leases: SessionLeases::default(),
            closing: AtomicBool::new(false),
            idempotent_sessions: RwLock::new(BTreeMap::new()),
            user_message_ids: tokio::sync::RwLock::new(user_message_ids),
            self_weak: std::sync::OnceLock::new(),
            task_router: std::sync::Mutex::new(None),
            task_tombstones: std::sync::Mutex::new(HashSet::new()),
            cached_mcp_tools: std::sync::Mutex::new(None),
            global_events: crate::transcript::EventSink::new(),
            idle_since: std::sync::Mutex::new(BTreeMap::new()),
            activity: tokio::sync::Notify::new(),
            resume_hist: pled_harness_types::LatencyHist::new(),
            history_pages: AtomicU64::new(0),
            memory_leases: RwLock::new(BTreeMap::new()),
            deferred_recovery: std::sync::Mutex::new(HashSet::new()),
            transport_statuses: std::sync::Mutex::new(Default::default()),
            transport_probe_running: AtomicBool::new(false),
            update: update::UpdateService::new(),
            sandbox,
        });

        let core_weak = Arc::downgrade(&core);
        let _ = core.self_weak.set(core_weak.clone());
        core.watch_secrets();
        let evict_core = core_weak.clone();
        core.providers()
            .on_transport_evicted(Arc::new(move |notice| {
                if let Some(core) = evict_core.upgrade() {
                    core.emit_global(Event::TransportEvicted {
                        provider: notice.transport,
                        cap: notice.cap,
                    });
                }
            }));
        let handle = router::start_task_router(core_weak, rx);
        *core.task_router.lock().unwrap_or_else(|p| p.into_inner()) = Some(handle);
        // The CLI transports' install/sign-in probe (`claude --version`, `claude auth
        // status`, `agy --version`) is not run here: it spawns processes nobody asked
        // for yet. The first `ListAuth` starts it (stale cache) and the result arrives
        // as `AuthUpdated` events; a config reload re-probes.
        core
    }

    /// MCP tool proxies built purely from the schema cache — no server is
    /// spawned here: a hit contributes its tools, a miss contributes nothing.
    /// `open_session` uses this so attach never waits on MCP work; the
    /// detached [`Self::spawn_mcp_tools_refresh`] task then runs the real
    /// listing and swaps the merged registry into every open session.
    /// A set the refresh (or `SetMcpServerEnabled`) already produced is
    /// itself a cache and is served as-is.
    pub(crate) fn get_mcp_tools_cached(&self) -> Vec<Arc<dyn Tool>> {
        if self.deps.mcp.server_names().is_empty() {
            return Vec::new();
        }
        if let Ok(guard) = self.cached_mcp_tools.lock()
            && let Some(tools) = guard.as_ref()
        {
            return tools.clone();
        }
        let tools = pled_harness_tools::builtin::mcp::mcp_tools_cached(self.deps.mcp.clone());
        if let Ok(mut guard) = self.cached_mcp_tools.lock() {
            *guard = Some(tools.clone());
        }
        tools
    }

    /// Post-attach MCP discovery, off the attach path: the real listing —
    /// which starts `lazy: false` servers and reaps idle ones — runs in a
    /// detached task, then the merged registry replaces every session's (and
    /// its main agent's) tools, the same swap `SetMcpServerEnabled` performs.
    /// The schema cache wrote the misses down, so the next open sees them.
    pub(crate) fn spawn_mcp_tools_refresh(&self) {
        if self.deps.mcp.server_names().is_empty() {
            return;
        }
        let Some(weak) = self.self_weak.get().cloned() else {
            return;
        };
        tokio::spawn(async move {
            let Some(core) = weak.upgrade() else {
                return;
            };
            let fresh_mcp_tools =
                pled_harness_tools::builtin::mcp::mcp_tools(core.deps.mcp.clone()).await;
            if let Ok(mut guard) = core.cached_mcp_tools.lock() {
                *guard = Some(fresh_mcp_tools.clone());
            }
            let mut new_tools = core.deps.tools.clone();
            for tool in &fresh_mcp_tools {
                new_tools.register(tool.clone());
            }
            if let Ok(sessions) = core.sessions.read() {
                for session in sessions.values() {
                    if let Ok(mut g) = session.tools.write() {
                        *g = new_tools.clone();
                    }
                    if let Some(main) = session.main_agent()
                        && let Ok(mut g) = main.tools.write()
                    {
                        *g = pled_harness_tools::orchestrator_tools(
                            &new_tools,
                            session.fusion_active(),
                        );
                    }
                }
            }
        });
    }

    /// Probe the OS sandbox runner so its status is known before the first
    /// session resolves, then confine the MCP servers by it. The daemon calls
    /// it once at start.
    pub async fn probe_os_sandbox(&self) {
        self.sandbox.probe_os().await;
        self.sandbox.refresh_mcp(&self.deps.mcp).await;
    }

    /// `Attach::New` creates a session (persisted immediately); `Resume` loads meta,
    /// plan, agents (as finished), tasks (as finished/killed) and the main agent's
    /// history (compaction summary + messages after it) from the store; `Latest`
    /// resumes the most recently updated session for `cwd` or creates one.
    pub async fn open_session(&self, attach: Attach) -> Result<SessionId, CoreError> {
        let id = open::open_session(self, attach).await?;
        if self.network.online()
            && let Some(session) = self.session(&id)
        {
            self.prewarm_route(&session.meta().model);
        }
        // Held for as long as the session is open, and given back by
        // `close_session`. Re-opening replaces the lease, so a reconnecting
        // client does not claim two shares of the ceiling.
        let lease = self.deps.tasks.memory().session_opened(&id);
        self.memory_leases
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id.clone(), lease);
        Ok(id)
    }

    pub fn providers(&self) -> Arc<ProviderRegistry> {
        self.providers
            .read()
            .map(|p| p.clone())
            .unwrap_or_else(|p| p.into_inner().clone())
    }

    pub fn config(&self) -> Arc<Config> {
        self.config
            .read()
            .map(|c| c.clone())
            .unwrap_or_else(|c| c.into_inner().clone())
    }

    /// Re-read config (api keys, providers, defaults) for NEW sessions. Existing
    /// sessions keep the provider instances they already resolved. Called by the
    /// daemon on every `Attach`.
    ///
    /// The registry is reloaded **in place** rather than replaced. Replacing the
    /// `Arc` would swap the provider out from under a running turn and would drop
    /// the shared [`pled_harness_provider::CatalogCache`] along with it, refetching every
    /// catalog; `ProviderRegistry::reload` rebuilds only the entries whose config
    /// changed and keeps the cache. Per the registry's own contract, a turn that
    /// already holds a provider keeps that instance until it finishes and only
    /// new lookups see the new world.
    pub fn reload_config(
        &self,
        mut config: Config,
        api_keys: &std::collections::BTreeMap<String, Option<String>>,
    ) -> Result<(), CoreError> {
        let auth = self.load_auth_store();
        self.refresh_secrets(&config, &auth);
        // Before the providers rebuild: a changed proxy rebuilds clients, a changed
        // resolver config re-measures in the background.
        if self.network.online() {
            pled_harness_net::runtime::apply_config(&config.network);
            self.apply_telemetry_config(&config);
        } else {
            network::isolate(&mut config);
        }
        let report = self
            .providers()
            .reload(&config, api_keys, Some(&auth))
            .map_err(CoreError::Provider)?;
        log::debug!(
            "config reloaded: {} added, {} rebuilt, {} removed, {} unchanged",
            report.added.len(),
            report.rebuilt.len(),
            report.removed.len(),
            report.unchanged.len()
        );
        if self.sandbox.set_config(&config.sandbox)
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            // The MCP servers are daemon-wide, so they follow the config, not a turn.
            let sandbox = Arc::clone(&self.sandbox);
            let mcp = Arc::clone(&self.deps.mcp);
            handle.spawn(async move { sandbox.refresh_mcp(&mcp).await });
        }
        let previous = self.config();
        let catalog_changed = previous.provider.allowed_models != config.provider.allowed_models
            || previous.privacy.zdr_only != config.privacy.zdr_only
            || previous.providers != config.providers;
        let memory_changed = previous.memory != config.memory
            || (catalog_changed
                && config.memory.embedder == pled_harness_types::MemoryEmbedder::Provider);
        if let Ok(mut c) = self.config.write() {
            *c = Arc::new(config);
        }
        if memory_changed {
            self.push_memory_status();
        }
        // A changed CLI command or a new transport changes what the probe sees.
        self.invalidate_transport_statuses();
        if catalog_changed && let Ok(handle) = tokio::runtime::Handle::try_current() {
            let core = self.self_weak.get().cloned().unwrap_or_default();
            handle.spawn(async move {
                let Some(core) = core.upgrade() else {
                    return;
                };
                let models = core.providers().list_all_models().await;
                core.broadcast_event(Event::ModelsUpdated { models });
            });
        }
        Ok(())
    }

    pub fn session(&self, id: &SessionId) -> Option<Arc<Session>> {
        self.sessions.read().ok()?.get(id).cloned()
    }

    pub(crate) fn session_lock(&self, id: &SessionId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .session_locks
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(
            locks
                .entry(id.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    pub fn session_ids(&self) -> Vec<SessionId> {
        self.sessions
            .read()
            .map(|s| s.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Event stream of a session: `(seq, event)`, seq monotonic per session.
    pub fn subscribe(&self, id: &SessionId) -> Option<broadcast::Receiver<(u64, Event)>> {
        self.session(id).map(|s| s.events.subscribe())
    }

    pub(crate) fn is_task_tombstoned(&self, task: &TaskId) -> bool {
        self.task_tombstones
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(task)
    }

    pub(crate) fn tombstone_tasks(&self, tasks: impl IntoIterator<Item = TaskId>) {
        self.task_tombstones
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extend(tasks);
    }

    /// A login, logout or account switch rebuilt a provider, so the catalog
    /// changed: push it to every attached client, or an open model palette
    /// keeps showing the provider as it was until someone asks again. The
    /// rebuild swaps the credential, not the cached catalog, so that
    /// provider's catalog is fetched again first — a new account can see
    /// other models than the old one.
    pub(crate) fn announce_catalog(&self, provider: &str) {
        let core = self.self_weak.get().cloned().unwrap_or_default();
        let provider = provider.to_string();
        tokio::spawn(async move {
            let Some(core) = core.upgrade() else {
                return;
            };
            let providers = core.providers();
            if let Some(handle) = providers.get(&provider) {
                providers
                    .catalog_cache()
                    .force_refresh(&provider, &handle)
                    .await;
            }
            let models = core.providers().list_all_models().await;
            core.broadcast_event(Event::ModelsUpdated { models });
        });
    }

    /// Emit a daemon-wide event. Unlike [`Self::broadcast_event`] this reaches every
    /// connected client, including one that never attached to a session.
    pub fn emit_global(&self, event: Event) -> u64 {
        self.global_events.emit(event)
    }

    /// Subscribe to daemon-wide events.
    pub fn subscribe_global(&self) -> tokio::sync::broadcast::Receiver<(u64, Event)> {
        self.global_events.subscribe()
    }

    /// Re-resolve the context window of every open session and tell the
    /// clients whose gauge changed. A session seeds its window when it opens,
    /// possibly before the reference catalog's disk copy or a refetch is in
    /// memory ([`ProviderRegistry::context_window`] reads only what is loaded);
    /// without this the gauge keeps the fallback until the session's next step.
    pub fn refresh_context_windows(&self) {
        let sessions: Vec<Arc<Session>> = self
            .sessions
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .cloned()
            .collect();
        for session in sessions {
            session.publish_context_window();
        }
    }

    pub fn broadcast_event(&self, event: Event) {
        if let Ok(guard) = self.sessions.read() {
            for session in guard.values() {
                session.events.emit(event.clone());
            }
        }
    }

    pub fn snapshot(&self, id: &SessionId) -> Option<SessionSnapshot> {
        self.session(id).map(|s| s.snapshot())
    }

    /// Resolves after session or memory job activity since the last wait (see
    /// [`Core::is_idle`]); lets the daemon re-plan idle housekeeping without polling.
    pub fn activity(&self) -> &tokio::sync::Notify {
        &self.activity
    }

    /// No memory job, request outliving its client or busy session (cron jobs included).
    pub fn is_idle(&self) -> bool {
        if self.memory_job_running() || self.leases.has_detached_requests() {
            return false;
        }
        let sessions = match self.sessions.read() {
            Ok(s) => s,
            Err(p) => p.into_inner(),
        };
        for session in sessions.values() {
            if session.is_busy() {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "core/allowlist_tests.rs"]
mod allowlist_tests;

#[cfg(test)]
#[path = "core/models_nowait_tests.rs"]
mod models_nowait_tests;

#[cfg(test)]
#[path = "core_tests.rs"]
mod core_tests;
