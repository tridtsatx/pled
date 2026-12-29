use std::sync::Arc;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::MockProvider;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{Attach, Config, ModelRoute};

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

use pled_harness_exec::{TaskEvent, TaskSpec};
use pled_harness_types::{AgentId, TaskInfo};
use tokio::sync::broadcast;

use super::start_task_router;
use crate::inject::Injection;

/// Run `true` as a background task to completion and return its terminal info.
async fn finished_task(
    core: &Core,
    sid: &pled_harness_types::SessionId,
    cwd: &std::path::Path,
) -> TaskInfo {
    let session = core.session(sid).unwrap();
    let mut spec = TaskSpec::new(sid.clone(), AgentId::main(), "true", cwd);
    // Only a backgrounded task's end is announced to its owner.
    spec.background = true;
    let info = session.tasks.spawn(spec).await.unwrap();
    for _ in 0..200 {
        if let Some(done) = session
            .tasks
            .list(Some(sid))
            .into_iter()
            .find(|t| t.id == info.id && t.status.is_terminal())
        {
            return done;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("task never finished");
}

/// Core's own router is stopped so only the router under test routes.
async fn stop_core_router(core: &Core) {
    let handle = core.task_router.lock().unwrap().take().unwrap();
    handle.abort();
    assert!(handle.await.unwrap_err().is_cancelled());
}

async fn finished_ids(agent: &crate::agent::Agent) -> Vec<pled_harness_types::TaskId> {
    tokio::time::timeout(Duration::from_secs(10), agent.injections.wait_nonempty())
        .await
        .expect("the router never queued a task notice");
    agent
        .injections
        .drain()
        .into_iter()
        .filter_map(|inj| {
            if let Injection::TaskFinished { task, .. } = inj {
                Some(task.id)
            } else {
                None
            }
        })
        .collect()
}

async fn assert_no_duplicate(
    tx: broadcast::Sender<TaskEvent>,
    handle: tokio::task::JoinHandle<()>,
    agent: &crate::agent::Agent,
) {
    drop(tx);
    handle.await.unwrap();
    // Ended handlers run off the receive loop. Only a *second* notice gets a quiet window.
    assert!(
        tokio::time::timeout(Duration::from_millis(500), agent.injections.wait_nonempty())
            .await
            .is_err(),
        "the router queued a duplicate notice"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn router_survives_lag_and_routes_a_later_ended() {
    let (core, _mock, tmp, sid) = setup().await;
    stop_core_router(&core).await;
    let session = core.session(&sid).unwrap();
    let main = session.main_agent().unwrap();
    // A held turn lock makes the wake a no-op, so injections stay queued to inspect.
    let _turn = main.turn_lock.try_lock().unwrap();

    let first = finished_task(&core, &sid, tmp.path()).await;
    let (tx, rx) = broadcast::channel::<TaskEvent>(4);
    for _ in 0..10 {
        tx.send(TaskEvent::Progress(first.clone())).unwrap();
    }
    // The first recv sees Lagged; the router must carry on.
    let handle = start_task_router(Arc::downgrade(&core), rx);
    let got = finished_ids(&main).await;
    assert_eq!(
        got,
        vec![first.id.clone()],
        "the recovery routes the lost Ended once"
    );
    assert!(!handle.is_finished(), "router must survive Lagged");

    let second = finished_task(&core, &sid, tmp.path()).await;
    tx.send(TaskEvent::Ended(second.clone())).unwrap();
    let got = finished_ids(&main).await;
    assert_eq!(got, vec![second.id.clone()]);
    assert_no_duplicate(tx, handle, &main).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lost_ended_is_injected_exactly_once_even_if_ended_arrives_later() {
    let (core, _mock, tmp, sid) = setup().await;
    stop_core_router(&core).await;
    let session = core.session(&sid).unwrap();
    let main = session.main_agent().unwrap();
    let _turn = main.turn_lock.try_lock().unwrap();

    let info = finished_task(&core, &sid, tmp.path()).await;
    let (tx, rx) = broadcast::channel::<TaskEvent>(4);
    for _ in 0..10 {
        tx.send(TaskEvent::Progress(info.clone())).unwrap();
    }
    let handle = start_task_router(Arc::downgrade(&core), rx);
    assert_eq!(finished_ids(&main).await, vec![info.id.clone()]);
    // The same Ended showing up now must not inject a second time.
    tx.send(TaskEvent::Ended(info)).unwrap();
    assert_no_duplicate(tx, handle, &main).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_duplicate_ended_is_routed_once_and_not_tombstoned() {
    let (core, _mock, tmp, sid) = setup().await;
    stop_core_router(&core).await;
    let session = core.session(&sid).unwrap();
    let main = session.main_agent().unwrap();
    let _turn = main.turn_lock.try_lock().unwrap();

    let info = finished_task(&core, &sid, tmp.path()).await;
    let (tx, rx) = broadcast::channel::<TaskEvent>(16);
    let handle = start_task_router(Arc::downgrade(&core), rx);
    tx.send(TaskEvent::Ended(info.clone())).unwrap();
    tx.send(TaskEvent::Ended(info.clone())).unwrap();
    let got = finished_ids(&main).await;
    assert_eq!(got, vec![info.id.clone()]);
    assert_no_duplicate(tx, handle, &main).await;
    // The bounded routed set dedups; the core's tombstones do not grow per task.
    assert!(!core.is_task_tombstoned(&info.id));
}

#[test]
fn routed_set_is_capped_and_raises_its_floor() {
    let mut set = super::RoutedSet::default();
    for i in 0..(super::ROUTED_CAP as u64 + 10) {
        assert!(set.mark(&pled_harness_types::TaskId::new(format!("t{i}")), 1000 + i));
    }
    assert_eq!(set.ids.len(), super::ROUTED_CAP);
    assert_eq!(set.order.len(), super::ROUTED_CAP);
    assert_eq!(set.floor_ms, 1000 + 9);
    assert!(!set.mark(&pled_harness_types::TaskId::new("t20"), 1020));
    // Evicted below the floor: a recovery leaves it alone.
    assert!(!set.may_route(&pled_harness_types::TaskId::new("t3"), 1003));
    assert!(set.may_route(&pled_harness_types::TaskId::new("new"), 999_999));
}

#[test]
fn an_unmarked_task_may_be_routed_again() {
    let mut set = super::RoutedSet::default();
    let id = pled_harness_types::TaskId::new("t");
    assert!(set.mark(&id, 10));
    set.unmark(&id);
    assert!(set.order.is_empty());
    assert!(set.may_route(&id, 10));
    assert!(set.mark(&id, 10));
}
