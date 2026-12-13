//! Build the core from config and paths.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use pled_harness_core::core::network::NetworkMode;
use pled_harness_core::{Core, CoreDeps};
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_plugin::{PluginHost, UiSink};
use pled_harness_provider::mock::MockResponse;
use pled_harness_provider::{MockProvider, OpenAiCompat, ProviderError, ProviderRegistry};
use pled_harness_store::{Store, StoreError};
use pled_harness_tools::builtin_tools_with;
use pled_harness_types::ModelRoute;

use crate::{DaemonError, DaemonOptions};

fn store_registry() -> &'static std::sync::Mutex<HashMap<PathBuf, Store>> {
    static REGISTRY: OnceLock<std::sync::Mutex<HashMap<PathBuf, Store>>> = OnceLock::new();
    REGISTRY.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

/// The one [`Store`] worker per database file in this process. The core and the
/// daemon's attach-admission path both take a handle here instead of opening a
/// second connection to the same file; `release_store` drops the entry once the
/// daemon that owns it is gone.
pub fn shared_store(path: &Path) -> Result<Store, StoreError> {
    let mut registry = store_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(store) = registry.get(path) {
        return Ok(store.clone());
    }
    let store = Store::open(path)?;
    registry.insert(path.to_path_buf(), store.clone());
    Ok(store)
}

pub fn release_store(path: &Path) {
    let mut registry = store_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    registry.remove(path);
}

struct DaemonUiSink {
    core: Arc<std::sync::RwLock<Option<std::sync::Weak<Core>>>>,
}

impl UiSink for DaemonUiSink {
    fn toast(&self, text: &str) {
        if let Ok(guard) = self.core.read()
            && let Some(weak) = guard.as_ref()
            && let Some(core) = weak.upgrade()
        {
            core.broadcast_event(pled_harness_types::Event::PluginToast {
                plugin: String::new(),
                text: text.to_string(),
            });
        }
    }

    fn status(&self, text: &str) {
        if let Ok(guard) = self.core.read()
            && let Some(weak) = guard.as_ref()
            && let Some(core) = weak.upgrade()
        {
            core.broadcast_event(pled_harness_types::Event::PluginStatus {
                plugin: String::new(),
                text: text.to_string(),
            });
        }
    }
}

/// Mock and PGO both pin a registry across reloads. Only PGO speaks HTTP,
/// to the replay server's numeric loopback address, never to a configured host.
fn providers(opts: &DaemonOptions) -> Result<(NetworkMode, ProviderRegistry), ProviderError> {
    if std::env::var_os("PLED_MOCK_PROVIDER").is_some() {
        let providers = if let Some(path) = std::env::var_os("PLED_MOCK_SCRIPT") {
            let path = Path::new(&path);
            let source = std::fs::read_to_string(path).map_err(|err| {
                ProviderError::Config(format!("PLED_MOCK_SCRIPT {}: {err}", path.display()))
            })?;
            ProviderRegistry::from_mock_script(&source).map_err(|err| {
                ProviderError::Config(format!("PLED_MOCK_SCRIPT {}: {err}", path.display()))
            })?
        } else {
            let mut providers = ProviderRegistry::offline();
            let mock = MockProvider::new("mock").without_request_log();
            for _ in 0..50 {
                mock.push(MockResponse::Text(
                    "Hello from the mock provider.".to_string(),
                ));
            }
            providers.insert(Arc::new(mock));
            providers.set_default_route(Some(ModelRoute::new("mock", "mock-model")));
            providers
        };
        // Remote e2e fixtures opt in to one literal loopback socket. An enabled
        // [remote] alone must not establish a connection, even after a reload.
        let relay = std::env::var("PLED_MOCK_RELAY").ok().filter(|url| {
            url.strip_prefix("ws://127.0.0.1:")
                .and_then(|s| s.strip_suffix("/v1/relay"))
                .is_some_and(|port| port.parse::<std::num::NonZeroU16>().is_ok())
        });
        return Ok((NetworkMode::Isolated { relay }, providers));
    }
    if let Some(value) = std::env::var_os("PLED_PGO_REPLAY_PORT") {
        let port = value
            .to_str()
            .and_then(|s| s.parse::<std::num::NonZeroU16>().ok())
            .ok_or_else(|| ProviderError::Config("invalid PLED_PGO_REPLAY_PORT".into()))?;
        let source = opts
            .config
            .providers
            .get("pgo")
            .ok_or_else(|| ProviderError::Config("missing [providers.pgo]".into()))?;
        let cfg = pled_harness_types::ProviderConfig {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            proxy: Some("none".into()),
            catalog: source.catalog,
            models: source.models.clone(),
            context_window: source.context_window,
            ..Default::default()
        };
        let mut providers = ProviderRegistry::offline();
        providers.insert(Arc::new(OpenAiCompat::new(
            "pgo",
            cfg,
            Default::default(),
            std::env::var("PGO_API_KEY").ok(),
            BTreeMap::new(),
        )?));
        providers.set_default_route(
            source
                .default_model()
                .map(|model| ModelRoute::new("pgo", model)),
        );
        return Ok((NetworkMode::Isolated { relay: None }, providers));
    }

    let api_keys = opts
        .config
        .providers
        .iter()
        .map(|(id, cfg)| (id.clone(), pled_harness_config::resolve_api_key(cfg)))
        .collect();
    pled_harness_core::core::network::install(&opts.config, &opts.paths);
    let providers = ProviderRegistry::from_config_at_paths(&opts.config, &api_keys, &opts.paths)?;
    providers.set_cache_path(opts.paths.catalog_cache_file());
    let ttl = std::time::Duration::from_secs(opts.config.provider.catalog_ttl_secs);
    let proxy = opts.config.provider.proxy.as_deref();
    if let Err(err) = providers.reference().enable(
        pled_harness_provider::reference::CATALOG_URL,
        opts.paths.reference_catalog_file(),
        ttl,
        proxy,
    ) {
        log::warn!("{err}");
    }
    if let Err(err) = providers
        .promos()
        .enable(opts.paths.promo_cache_file(), ttl, proxy)
    {
        log::warn!("{err}");
    }
    Ok((NetworkMode::Online, providers))
}

/// Wire the daemon's providers, tools and services once, before accepting clients.
pub async fn build_core(opts: &DaemonOptions) -> Result<Arc<Core>, DaemonError> {
    opts.paths.ensure_dirs().map_err(DaemonError::Io)?;

    // Image store: shared with the TUI; LRU-evicted once here (no timer).
    if pled_harness_image::store::init(opts.paths.images_dir())
        && let Some(images) = pled_harness_image::store::global()
        && let Err(err) = images.evict(
            pled_harness_image::store::MAX_STORE_BYTES,
            pled_harness_image::store::MAX_STORE_FILES,
        )
    {
        log::warn!("image store eviction failed: {err}");
    }

    // The provider governors take their ceiling from a process-wide atomic that
    // every request reads, so this is the one config limit the daemon applies
    // for real. `pled-harness-config` clamps the value into the range the runtime
    // accepts on load; the runtime stays the authority on what it takes.
    let concurrency = usize::try_from(opts.config.limits.max_provider_concurrency)
        .unwrap_or(pled_harness_provider::DEFAULT_PROVIDER_CONCURRENCY);
    if let Err(error) = pled_harness_provider::set_provider_concurrency_ceiling(concurrency) {
        log::warn!("provider concurrency {concurrency} rejected by the runtime: {error}");
    }

    let (network, providers) = providers(opts)?;
    let core_slot: Arc<std::sync::RwLock<Option<std::sync::Weak<Core>>>> =
        Arc::new(std::sync::RwLock::new(None));
    let ui_sink = Arc::new(DaemonUiSink {
        core: core_slot.clone(),
    });

    let plugin_host = Arc::new(if network.online() {
        PluginHost::load(&opts.config.plugins, ui_sink).await
    } else {
        PluginHost::new()
    });
    // Installs land in the same directory the host scans, so a fetched plugin is
    // picked up like a hand-written one.
    let marketplace = Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
        Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
        opts.paths.cache_dir.join("marketplace"),
        PluginHost::install_dir(&opts.config.plugins),
        pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
    ));

    // The daemon-wide layer. Each session layers its project's skill dirs
    // over it (`SkillOverlay`); load warnings stay on the registry and reach
    // the client through `Reply::Skills`.
    let skill_registry = if opts.config.skills.enabled {
        let mut dirs = if opts.config.skills.dirs.is_empty() {
            vec![opts.paths.skills_dir()]
        } else {
            opts.config.skills.dirs.clone()
        };
        // A plugin installed from a marketplace keeps its skills in the Claude
        // Code layout, which is the one this loader reads: pointing it at those
        // directories is what makes an installed plugin's skills actually work.
        dirs.extend(marketplace.skill_dirs());
        let (reg, warnings) = pled_harness_skills::SkillRegistry::load(&dirs);
        for warning in &warnings {
            log::warn!("{warning}");
        }
        Arc::new(
            reg.with_policy(
                opts.config.skills.pinned.clone(),
                opts.config.skills.disabled.clone(),
            )
            .with_usage_path(opts.paths.skill_usage_file()),
        )
    } else {
        Arc::new(pled_harness_skills::SkillRegistry::default())
    };

    // `read` is built with the `[read]` settings (outline threshold) in place.
    let mut tools = builtin_tools_with(&opts.config.web, &opts.config.read);
    // The context-quality checkpoint tool, at the daemon level on purpose: the
    // detached MCP refresh rebuilds every session's registry from
    // `core.deps.tools` plus the MCP set, so anything a session added on its
    // own is wiped the moment that lands.
    if opts.config.ui.analyze_checkpoint_every > 0 {
        tools.register(Arc::new(
            pled_harness_tools::builtin::checkpoint::CheckpointTool::default(),
        ));
    }
    // `[tools.<name>] enabled = false` drops the tool from the model schema and
    // refuses later registrations (plugins, skill, per-session MCP tools).
    tools.apply_disabled(opts.config.disabled_tool_names().map(str::to_string));
    for tool in pled_harness_tools::builtin::plugin::plugin_tools(plugin_host.clone()) {
        tools.register(tool);
    }
    if opts.config.skills.enabled {
        tools.register(Arc::new(
            pled_harness_tools::builtin::skill::SkillTool::new(
                skill_registry.clone(),
                opts.config.skills.max_body_bytes,
            )
            .with_inline_bytes(opts.config.skills.inline_bytes),
        ));
        tools.register(Arc::new(pled_harness_tools::builtin::SkillSearchTool::new(
            skill_registry.clone(),
        )));
    }

    // The tool memory ceiling. Built once, here, from the user's percentage and
    // the machine it is actually running on: a cap derived from a total nobody
    // measured would be a guess, and a guessed cap is worse than none because
    // it fails unpredictably under load. A machine whose RAM cannot be read
    // gets no cap, which `MemoryPolicy` treats as "unknown", not as "zero".
    let memory = pled_harness_exec::memlimit::MemoryLimiter::new(
        pled_harness_exec::memcap::MemoryPolicy::from_ui(
            &opts.config.ui,
            pled_harness_exec::memrlimit::machine_ram_bytes().unwrap_or(0),
        ),
    );
    if let Some(ceiling) = memory.ceiling() {
        log::info!(
            "tool memory: {:?} at {} for one session",
            ceiling.kind,
            pled_harness_exec::memcap::human_bytes(ceiling.bytes)
        );
    }
    let tasks = TaskManager::with_limits(
        opts.paths.spool_dir(),
        opts.config.exec.clone(),
        opts.config.resources.clone(),
        memory,
    );
    // Files `pled mcp call` wrote for sessions of an earlier run belong to no session now.
    if let Err(err) = std::fs::remove_dir_all(opts.paths.mcp_blob_dir())
        && err.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("sweeping the MCP result files: {err}");
    }
    // MCP servers declared by installed plugins join the configured ones under a
    // `<plugin>/<server>` name, so two plugins cannot collide on `github`.
    let mut mcp_servers = BTreeMap::new();
    if network.online() {
        mcp_servers.clone_from(&opts.config.mcp.servers);
        for (name, decl) in marketplace.mcp_servers() {
            mcp_servers
                .entry(name)
                .or_insert(pled_harness_types::McpServerConfig {
                    command: decl.command,
                    args: decl.args,
                    env: decl.env,
                    url: decl.url,
                    headers: decl.headers,
                    enabled: true,
                    lazy: true,
                    timeout_secs: pled_harness_types::McpServerConfig::default().timeout_secs,
                    mode: None,
                    description: None,
                });
        }
    }

    // The pool is daemon-wide: one running server answers every session. Its stdio
    // servers are confined by the user's `[sandbox]` config alone (never a project
    // file), in `Paths::mcp_work_dir`; `Core::probe_os_sandbox` hands the pool its
    // launch below (`McpPool::set_sandbox`), and a config change re-resolves it.
    // Policy and rationale: `pled_harness_core::sandbox::mcp`.
    let mcp = McpPool::new(mcp_servers, Some(opts.paths.mcp_cache_dir()), None);
    mcp.set_idle_timeout_secs(opts.config.mcp.idle_timeout_secs);
    mcp.set_cli_policy(opts.config.mcp.mode, opts.config.mcp.cli_threshold_tokens);
    let store = shared_store(&opts.paths.db_file()).map_err(DaemonError::Store)?;
    // Measured model speeds the model lists carry (`ModelInfo.measured_tps`).
    match store.model_throughputs().await {
        Ok(rows) => {
            for row in rows {
                providers
                    .measured_speeds()
                    .set(&row.provider, &row.model, row.tps as f32);
            }
        }
        Err(err) => log::warn!("loading measured model speeds: {err}"),
    }
    // What earlier runs learned about each route's prompt cache (`Session::cache_profile`).
    match store.cache_evidences().await {
        Ok(rows) => {
            for row in rows {
                providers
                    .cache_board()
                    .seed(&row.provider, &row.model, row.evidence);
            }
        }
        Err(err) => log::warn!("loading the cache evidence: {err}"),
    }

    let deps = CoreDeps {
        config: Arc::clone(&opts.config),
        paths: opts.paths.clone(),
        providers: Arc::new(providers),
        tools,
        tasks,
        mcp: mcp.clone(),
        plugins: plugin_host,
        marketplace,
        store,
        app_version: opts.app_version.clone(),
        skills: skill_registry,
    };

    let core = Core::with_network(deps, network).await;
    core.configure_mcp_cli(opts.socket.clone(), std::env::current_exe()?)?;
    // Before any session resolves its policy: is the OS sandbox usable here?
    core.probe_os_sandbox().await;
    if let Ok(mut slot) = core_slot.write() {
        *slot = Some(Arc::downgrade(&core));
    }
    // Without a telemetry instance attach, turns and reload cannot start a send.
    if core.network.online() {
        core.spawn_network_events();
        pled_harness_telemetry::kick(pled_harness_telemetry::start(
            opts.paths.state_dir.clone(),
            &opts.app_version,
            &opts.config.telemetry,
            opts.config.provider.proxy.as_deref(),
        ));
    }

    let sampling_handler = Arc::new(pled_harness_core::sampling::CoreSamplingHandler::new(
        Arc::downgrade(&core),
    ));
    mcp.set_sampling_handler(sampling_handler);
    mcp.set_sampling_config(
        opts.config.mcp.sampling,
        opts.config.mcp.sampling_max_tokens,
    );

    Ok(core)
}

#[cfg(test)]
mod store_tests {
    use std::path::Path;

    use pled_harness_types::SessionId;

    use super::{release_store, shared_store};

    fn open_db_handles(path: &Path) -> Option<usize> {
        let entries = std::fs::read_dir("/proc/self/fd").ok()?;
        let target = std::fs::canonicalize(path).ok()?;
        Some(
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| {
                    std::fs::read_link(entry.path())
                        .ok()
                        .and_then(|link| std::fs::canonicalize(link).ok())
                        .is_some_and(|open| open == target)
                })
                .count(),
        )
    }

    #[tokio::test]
    async fn shared_store_is_one_worker_per_database_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("shared.sqlite");
        let missing = SessionId::new("missing");

        let first = shared_store(&path).unwrap();
        let Some(opened) = open_db_handles(&path) else {
            return;
        };
        assert_eq!(opened, 1, "shared_store opened {opened} handles");

        let second = shared_store(&path).unwrap();
        assert_eq!(
            open_db_handles(&path),
            Some(opened),
            "a second worker was opened on the same file"
        );
        assert!(first.get_session(&missing).await.is_ok());
        assert!(second.get_session(&missing).await.is_ok());

        drop(first);
        drop(second);
        release_store(&path);
        let reopened = shared_store(&path).unwrap();
        assert!(
            reopened.get_session(&missing).await.is_ok(),
            "a released entry handed out a dead worker"
        );
    }
}
