use std::sync::Arc;
use std::time::{Duration, Instant};

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::MockProvider;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{Attach, Config, ModelRoute, MonitorCondition};

use crate::core::{Core, CoreDeps};

async fn setup() -> (
    Arc<Core>,
    Arc<MockProvider>,
    tempfile::TempDir,
    pled_harness_types::SessionId,
) {
    let temp_dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let exec_cfg = pled_harness_types::ExecConfig {
        yield_after_secs: 1,
        stall_secs: 100,
        max_spool_bytes: 50 * 1024 * 1024,
        tail_bytes: 64 * 1024,
        kill_grace_secs: 5,
        max_tasks: 64,
        default_timeout_secs: 60,
        ..Default::default()
    };
    let tasks = TaskManager::new(temp_dir.path().to_path_buf(), exec_cfg);
    let mcp = McpPool::new(Default::default(), None, None);
    let mock = Arc::new(MockProvider::new("mock"));
    let mut reg = ProviderRegistry::empty();
    reg.insert(mock.clone());
    reg.set_default_route(Some(ModelRoute {
        provider: "mock".into(),
        model: "mock-model".into(),
    }));
    let mut config = Config::default();
    config.provider.default = Some("mock/mock-model".to_string());
    let paths = Paths::under(temp_dir.path());
    let deps = CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(config),
        paths,
        providers: Arc::new(reg),
        tools: ToolRegistry::new(),
        tasks,
        mcp,
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store,
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    let core = Core::new(deps).await;
    let sid = core
        .open_session(Attach::New {
            cwd: temp_dir.path().to_path_buf(),
            model: Some(ModelRoute {
                provider: "mock".into(),
                model: "mock-model".into(),
            }),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    (core, mock, temp_dir, sid)
}

fn tick(base: Instant, secs: u64) -> Instant {
    base + Duration::from_secs(secs)
}

#[tokio::test]
async fn idle_session_is_evicted_on_second_sighting_and_resumes() {
    let (core, _mock, _tmp, sid) = setup().await;
    let base = Instant::now();
    let now_ms = pled_harness_types::now_ms();
    let max_idle = Duration::from_secs(600);

    // Not idle long enough by `updated_at`.
    assert_eq!(core.evict_idle_at(max_idle, base, now_ms), 0);
    let later_ms = now_ms + 601_000;
    // First idle sighting only starts the clock.
    assert_eq!(core.evict_idle_at(max_idle, tick(base, 1), later_ms), 0);
    assert!(core.session(&sid).is_some());
    // Seen idle for max_idle: evicted.
    assert_eq!(core.evict_idle_at(max_idle, tick(base, 602), later_ms), 1);
    assert!(core.session(&sid).is_none());
    assert!(core.idle_since.lock().unwrap().is_empty());

    let resumed = core
        .open_session(Attach::Resume {
            session: sid.clone(),
        })
        .await
        .unwrap();
    assert_eq!(resumed, sid);
    let session = core.session(&sid).unwrap();
    assert!(
        session
            .agent(&pled_harness_types::AgentId::main())
            .is_some()
    );
}

#[tokio::test]
async fn subscribed_session_is_never_evicted() {
    let (core, _mock, _tmp, sid) = setup().await;
    let _rx = core.subscribe(&sid).unwrap();
    let base = Instant::now();
    let later_ms = pled_harness_types::now_ms() + 601_000;
    let max_idle = Duration::from_secs(600);
    assert_eq!(core.evict_idle_at(max_idle, base, later_ms), 0);
    assert_eq!(core.evict_idle_at(max_idle, tick(base, 700), later_ms), 0);
    assert!(core.session(&sid).is_some());
}

#[tokio::test]
async fn only_live_monitors_prevent_idle_eviction() {
    let (core, _mock, _tmp, sid) = setup().await;
    let session = core.session(&sid).unwrap();
    let now_ms = session.meta().updated_at_ms + 601_000;
    let max_idle = Duration::from_secs(600);
    let base = Instant::now();
    let monitor = session
        .scheduler
        .add_monitor(
            "watch".into(),
            MonitorCondition::FileExists {
                path: "later".into(),
            },
            None,
            now_ms,
        )
        .unwrap();

    assert_eq!(core.next_eviction_at(max_idle, base, now_ms), None);
    assert_eq!(core.evict_idle_at(max_idle, base, now_ms), 0);
    let stopped = tick(base, 600);
    assert_eq!(core.evict_idle_at(max_idle, stopped, now_ms), 0);

    session.scheduler.stop_monitor(&monitor.id).unwrap();
    drop(session);
    assert_eq!(
        core.next_eviction_at(max_idle, stopped, now_ms),
        Some(stopped)
    );
    assert_eq!(core.evict_idle_at(max_idle, stopped, now_ms), 0);
    assert_eq!(core.evict_idle_at(max_idle, tick(stopped, 600), now_ms), 1);
    assert!(core.session(&sid).is_none());
}

#[tokio::test]
async fn busy_session_is_never_evicted() {
    let (core, _mock, tmp, sid) = setup().await;
    let session = core.session(&sid).unwrap();
    session
        .tasks
        .spawn(pled_harness_exec::TaskSpec::new(
            sid.clone(),
            pled_harness_types::AgentId::main(),
            "sleep 30",
            tmp.path(),
        ))
        .await
        .unwrap();
    drop(session);
    let base = Instant::now();
    let later_ms = pled_harness_types::now_ms() + 601_000;
    let max_idle = Duration::from_secs(600);
    assert_eq!(core.evict_idle_at(max_idle, base, later_ms), 0);
    assert_eq!(core.evict_idle_at(max_idle, tick(base, 700), later_ms), 0);
    assert!(core.session(&sid).is_some());
    core.close_session(&sid).await;
}

#[test]
fn eviction_deadline_waits_for_both_clocks() {
    let base = Instant::now();
    let max_idle = Duration::from_secs(600);
    let now_ms = 1_000_000_000;
    // Clock not started: due now (the call starts it).
    assert_eq!(
        super::eviction_deadline(None, 0, max_idle, base, now_ms),
        base
    );
    // Started 100 s ago and quiet for long: evictable 500 s from now.
    let since = base;
    let now = tick(base, 100);
    assert_eq!(
        super::eviction_deadline(Some(since), 0, max_idle, now, now_ms),
        tick(base, 600)
    );
    // Updated 590 s ago: updated_at is the later clock, 10 s left on it... but the
    // watch (500 s left) still dominates.
    assert_eq!(
        super::eviction_deadline(Some(since), now_ms - 590_000, max_idle, now, now_ms),
        tick(base, 600)
    );
    // Watch started long ago, updated 10 s ago: 590 s on updated_at.
    let old = base - Duration::from_secs(5000);
    assert_eq!(
        super::eviction_deadline(Some(old), now_ms - 10_000, max_idle, now, now_ms),
        now + Duration::from_secs(590)
    );
}

#[tokio::test]
async fn next_deadline_follows_the_idle_clock_and_skips_watched_sessions() {
    let (core, _mock, _tmp, sid) = setup().await;
    let base = Instant::now();
    let later_ms = pled_harness_types::now_ms() + 601_000;
    let max_idle = Duration::from_secs(600);
    // Nothing idle long enough by updated_at yet: a fresh session still has a deadline
    // (it is idle, just not evictable) only once the clock starts.
    assert_eq!(core.next_eviction_at(max_idle, base, later_ms), Some(base));
    assert_eq!(core.evict_idle_at(max_idle, base, later_ms), 0);
    assert_eq!(
        core.next_eviction_at(max_idle, tick(base, 5), later_ms),
        Some(tick(base, 600))
    );
    // A subscriber makes it ineligible: nothing to wait for.
    let _rx = core.subscribe(&sid).unwrap();
    assert_eq!(
        core.next_eviction_at(max_idle, tick(base, 5), later_ms),
        None
    );
}
