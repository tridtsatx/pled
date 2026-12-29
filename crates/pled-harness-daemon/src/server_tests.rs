use std::sync::Arc;
use std::time::{Duration, Instant};

use pled_harness_core::core::network::NetworkMode;
use pled_harness_core::schedule::CHECK_TIMEOUT_SECS;
use pled_harness_core::{Core, CoreDeps};
use pled_harness_plugin::marketplace::{HttpFetcher, Marketplace, cache::DEFAULT_TTL_SECS};
use pled_harness_provider::{MockProvider, ProviderRegistry};
use pled_harness_types::{Attach, ModelRoute, MonitorCondition, MonitorStatus};

use super::{IdleSchedule, SESSION_MAX_IDLE};

#[tokio::test(start_paused = true)]
async fn last_monitor_failure_wakes_idle_shutdown_countdown() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(tmp.path());
    let mut providers = ProviderRegistry::offline();
    providers.insert(Arc::new(MockProvider::new("mock")));
    let deps = CoreDeps {
        marketplace: Arc::new(Marketplace::new(
            Arc::new(HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            DEFAULT_TTL_SECS,
        )),
        paths,
        config: Default::default(),
        providers: Arc::new(providers),
        tools: pled_harness_tools::ToolRegistry::new(),
        tasks: pled_harness_exec::TaskManager::new(tmp.path().to_path_buf(), Default::default()),
        mcp: pled_harness_mcp::McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: pled_harness_store::Store::open_in_memory().unwrap(),
        app_version: "0.1.0-test".into(),
        skills: Default::default(),
    };
    let core = Core::with_network(deps, NetworkMode::Isolated { relay: None }).await;
    let sid = core
        .open_session(Attach::New {
            cwd: tmp.path().to_path_buf(),
            model: Some(ModelRoute::new("mock", "mock-model")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = core.session(&sid).unwrap();
    session
        .scheduler
        .add_monitor(
            "build log".into(),
            MonitorCondition::FileMatches {
                // Reading a directory fails, unlike a missing file which just retries.
                path: ".".into(),
                pattern: "done".into(),
            },
            None,
            pled_harness_types::now_ms(),
        )
        .unwrap();

    let disconnected = Instant::now();
    let idle_timeout = Duration::from_secs(2);
    let mut schedule = IdleSchedule::new(disconnected, Some(idle_timeout));
    schedule.observe(
        disconnected,
        0,
        core.is_idle(),
        core.next_eviction_deadline(SESSION_MAX_IDLE),
    );
    assert_eq!(schedule.next_deadline(), None);

    // No client or event subscriber remains: only Core::activity can wake the loop.
    let wake = tokio::time::timeout(
        Duration::from_secs(CHECK_TIMEOUT_SECS + 1),
        core.activity().notified(),
    )
    .await;
    assert_eq!(
        session.scheduler.monitors()[0].status,
        MonitorStatus::Failed
    );
    wake.expect("failed monitor left the daemon parked");

    let failed = disconnected + Duration::from_secs(30);
    schedule.observe(
        failed,
        0,
        core.is_idle(),
        core.next_eviction_deadline(SESSION_MAX_IDLE),
    );
    assert_eq!(schedule.next_deadline(), Some(failed + idle_timeout));
    assert!(!schedule.due(failed).shutdown);
    assert!(schedule.due(failed + idle_timeout).shutdown);
}
