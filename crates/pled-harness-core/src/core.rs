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
pub(crate) mod memory_handlers;
mod messages;
pub mod network;
pub(crate) mod open;
pub(crate) mod permission_handlers;
pub(crate) mod process_stats;
pub(crate) mod reports;
pub(crate) mod reset_credits;
pub(crate) mod router;
mod schedule;
pub(crate) mod sessions;
pub(crate) mod skills;
pub(crate) mod stats;
pub(crate) mod telemetry;
pub(crate) mod transport_status;
pub(crate) mod update;
mod upload;
pub mod voice;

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

/// Maximum tombstoned task IDs kept in memory (FIFO-evicted).
pub(crate) const MAX_TASK_TOMBSTONES: usize = 4096;
/// Maximum idempotent session identity bindings kept in memory (FIFO-evicted).
pub(crate) const MAX_IDEMPOTENT_SESSIONS: usize = 2048;

pub(crate) struct BoundedTombstones {
    set: HashSet<TaskId>,
    order: std::collections::VecDeque<TaskId>,
}

impl BoundedTombstones {
    fn new() -> Self {
        Self {
            set: HashSet::new(),
            order: std::collections::VecDeque::new(),
        }
    }

    fn contains(&self, task: &TaskId) -> bool {
        self.set.contains(task)
    }

    fn extend(&mut self, tasks: impl IntoIterator<Item = TaskId>) {
        for task in tasks {
            if self.set.insert(task.clone()) {
                self.order.push_back(task);
                while self.order.len() > MAX_TASK_TOMBSTONES {
                    if let Some(evicted) = self.order.pop_front() {
                        self.set.remove(&evicted);
                    }
                }
            }
        }
    }
}

pub(crate) struct BoundedIdempotentSessions {
    map: BTreeMap<SessionId, SessionId>,
    order: std::collections::VecDeque<SessionId>,
}

impl BoundedIdempotentSessions {
    fn new() -> Self {
        Self {
            map: BTreeMap::new(),
            order: std::collections::VecDeque::new(),
        }
    }

    pub(crate) fn get(&self, identity: &SessionId) -> Option<&SessionId> {
        self.map.get(identity)
    }

    pub(crate) fn bind(&mut self, identity: &SessionId, session: SessionId) -> SessionId {
        if let Some(existing) = self.map.get(identity) {
            return existing.clone();
        }
        self.map.insert(identity.clone(), session.clone());
        self.order.push_back(identity.clone());
        while self.order.len() > MAX_IDEMPOTENT_SESSIONS {
            if let Some(evicted) = self.order.pop_front() {
                self.map.remove(&evicted);
            }
        }
        session
    }

    pub(crate) fn forget(&mut self, id: &SessionId) {
        self.map
            .retain(|identity, session| identity != id && session != id);
        self.order
            .retain(|identity| self.map.contains_key(identity));
    }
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
    /// In-flight MCP OAuth login tasks keyed by server name (single-flight per server).
    pub(crate) active_mcp_auths: tokio::sync::Mutex<BTreeMap<String, auth_handlers::ActiveLogin>>,
    /// Live plugin host; swapped atomically on `Request::ReloadPlugins`.
    pub(crate) plugins: arc_swap::ArcSwap<pled_harness_plugin::PluginHost>,
    /// Lazily bound loopback HTTP MCP hub (zero idle sockets until first request).
    http_mcp_hub: tokio::sync::OnceCell<Arc<pled_harness_mcp::server::HttpMcpHub>>,
    pub(crate) sessions: RwLock<BTreeMap<SessionId, Arc<Session>>>,
    session_locks: RwLock<BTreeMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    leases: SessionLeases,
    pub(crate) closing: AtomicBool,
    pub(crate) idempotent_sessions: RwLock<BoundedIdempotentSessions>,
    pub(crate) user_message_ids: tokio::sync::RwLock<BTreeMap<SessionId, SessionUserMessageIds>>,
    pub(crate) self_weak: std::sync::OnceLock<std::sync::Weak<Core>>,
    /// Routes `TaskEvent`s to the owning session (injections + UI events).
    pub(crate) task_router: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    pub(crate) task_tombstones: std::sync::Mutex<BoundedTombstones>,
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
    pub(crate) evictions: AtomicU64,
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
    /// Files remote clients upload for a message (owner: `core/upload.rs`; cap and eviction:
    /// `crate::uploads`).
    pub(crate) uploads: crate::uploads::UploadStore,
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
        let uploads = crate::uploads::UploadStore::new(deps.paths.uploads_dir());
        // The last CLI probe, so the first `ListAuth` after a restart is not empty.
        let config_for_statuses = Arc::clone(&deps.config);
        let status_cache_path = deps.paths.transport_status_cache_file();
        let plugins = arc_swap::ArcSwap::from(deps.plugins.clone());
        let core = Arc::new(Core {
            network,
            deps,
            providers,
            config,
            auth_driver,
            next_login_id: AtomicU64::new(1),
            active_logins: tokio::sync::Mutex::new(BTreeMap::new()),
            active_mcp_auths: tokio::sync::Mutex::new(BTreeMap::new()),
            plugins,
            http_mcp_hub: tokio::sync::OnceCell::new(),
            sessions: RwLock::new(BTreeMap::new()),
            session_locks: RwLock::new(BTreeMap::new()),
            leases: SessionLeases::default(),
            closing: AtomicBool::new(false),
            idempotent_sessions: RwLock::new(BoundedIdempotentSessions::new()),
            user_message_ids: tokio::sync::RwLock::new(user_message_ids),
            self_weak: std::sync::OnceLock::new(),
            task_router: std::sync::Mutex::new(None),
            task_tombstones: std::sync::Mutex::new(BoundedTombstones::new()),
            cached_mcp_tools: std::sync::Mutex::new(None),
            global_events: crate::transcript::EventSink::new(),
            idle_since: std::sync::Mutex::new(BTreeMap::new()),
            activity: tokio::sync::Notify::new(),
            evictions: AtomicU64::new(0),
            resume_hist: pled_harness_types::LatencyHist::new(),
            history_pages: AtomicU64::new(0),
            memory_leases: RwLock::new(BTreeMap::new()),
            deferred_recovery: std::sync::Mutex::new(HashSet::new()),
            transport_statuses: std::sync::Mutex::new(Core::load_transport_statuses(
                &config_for_statuses,
                &status_cache_path,
            )),
            transport_probe_running: AtomicBool::new(false),
            update: update::UpdateService::new(),
            uploads,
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

    /// Snapshot of the live (hot-reloadable) plugin host.
    pub fn plugins(&self) -> Arc<pled_harness_plugin::PluginHost> {
        self.plugins.load_full()
    }

    /// Lazily bind and return the daemon's loopback Streamable HTTP MCP hub.
    /// Zero sockets or tasks are allocated until the first caller invokes this.
    pub async fn http_mcp_hub(
        &self,
    ) -> Result<Arc<pled_harness_mcp::server::HttpMcpHub>, CoreError> {
        if self.closing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(CoreError::Invalid("core is shutting down".to_string()));
        }
        let hub = self
            .http_mcp_hub
            .get_or_try_init(|| async {
                pled_harness_mcp::server::HttpMcpHub::bind()
                    .await
                    .map_err(|e| CoreError::Invalid(format!("http mcp hub: {e}")))
            })
            .await?;
        Ok(Arc::clone(hub))
    }

    /// Generate an image or video resolved relative to `cwd`.
    pub async fn generate_media_for_cwd(
        &self,
        cwd: std::path::PathBuf,
        req: pled_harness_tools::host::ToolMediaRequest,
    ) -> Result<pled_harness_types::media::MediaGenResult, CoreError> {
        crate::media::generate(
            self,
            &cwd,
            crate::media::MediaParams {
                kind: req.kind,
                prompt: req.prompt,
                model: req.model,
                size: req.size,
                aspect_ratio: req.aspect_ratio,
                duration_secs: req.duration_secs,
                count: req.count.map(|c| c.min(u8::MAX as u32) as u8),
                reference_images: req.reference_images,
                output_path: req.output_path,
            },
        )
        .await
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
        let previous = self.config();
        let catalog_changed = previous.provider.allowed_models != config.provider.allowed_models
            || previous.privacy.zdr_only != config.privacy.zdr_only
            || previous.providers != config.providers;
        let transports_sig = (previous.transports != config.transports)
            .then(|| transport_status::config_sig(&config));
        let beginner_mode = config.ui.beginner_mode;
        if previous.resources != config.resources {
            self.deps.tasks.reconfigure_resources(&config.resources);
        }
        if previous.exec != config.exec {
            self.deps.tasks.reconfigure_exec(&config.exec);
        }
        if previous.ui.tool_memory_percent != config.ui.tool_memory_percent
            || previous.ui.tool_memory_split_sessions != config.ui.tool_memory_split_sessions
        {
            self.deps.tasks.reconfigure_memory(&config.ui);
        }
        if let Ok(mut c) = self.config.write() {
            *c = Arc::new(config.clone());
        }
        self.update_config_changed(&previous, &config);
        if let Ok(sessions) = self.sessions.read() {
            for session in sessions.values() {
                session
                    .beginner_mode
                    .store(beginner_mode, std::sync::atomic::Ordering::Relaxed);
            }
        }
        // A changed CLI command or a new transport changes what the probe sees;
        // an unchanged `[transports]` keeps the probe it has (every `Attach`
        // reloads the config, and a re-probe spawns the CLIs).
        if let Some(sig) = transports_sig {
            self.transports_config_changed(sig);
        }
        if catalog_changed && let Ok(handle) = tokio::runtime::Handle::try_current() {
            let core = self.self_weak.get().cloned().unwrap_or_default();
            handle.spawn(async move {
                let Some(core) = core.upgrade() else {
                    return;
                };
                let models = core.providers().list_all_models().await;
                core.emit_global(Event::ModelsUpdated { models });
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
            core.emit_global(Event::ModelsUpdated { models });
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

    pub fn snapshot_window(
        &self,
        id: &SessionId,
        history_limit: Option<u32>,
        after_item_seq: Option<u64>,
    ) -> Option<SessionSnapshot> {
        self.session(id)
            .map(|s| s.snapshot_window(history_limit, after_item_seq))
    }

    /// Resolves after a session's status changed since the last wait (see
    /// [`Core::is_idle`]); lets the daemon re-plan idle housekeeping without polling.
    pub fn activity(&self) -> &tokio::sync::Notify {
        &self.activity
    }

    /// No session busy in the [`crate::session::Session::is_busy`] sense (cron jobs
    /// included) — the idle-timeout's test.
    pub fn is_idle(&self) -> bool {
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
