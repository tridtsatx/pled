//! `ListModels` answers from what is known; a slow catalog is refreshed in the
//! background and pushed as `ModelsUpdated`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::MockProvider;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{Attach, Config, Event, ModelInfo, ModelRoute, Reply, Request};

use crate::core::{Core, CoreDeps};

fn model(provider: &str, name: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, name),
        display_name: name.to_string(),
        ..Default::default()
    }
}

async fn core_with(providers: Vec<Arc<MockProvider>>) -> (Arc<Core>, tempfile::TempDir) {
    let temp_dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let tasks = TaskManager::new(temp_dir.path().to_path_buf(), Default::default());
    let config = Config::default();
    // `empty()`, not `from_config_*`: those always add the keyless OpenCode Zen
    // builtin, whose catalog is fetched over the real network.
    let mut reg = ProviderRegistry::empty();
    for p in providers {
        reg.insert(p);
    }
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
        mcp: McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store,
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    (Core::new(deps).await, temp_dir)
}

async fn list(core: &Core) -> Vec<String> {
    let Some(Reply::Models { models }) = core.handle_global(&Request::ListModels).await else {
        panic!("expected Reply::Models");
    };
    models.into_iter().map(|m| m.route.to_string()).collect()
}

/// Antigravity-shaped: its catalog request never answers (the real one times
/// out after 20 s), which must not hold the reply of a client with a deadline.
#[tokio::test]
async fn list_models_replies_promptly_while_a_provider_hangs() {
    let fast = Arc::new(MockProvider::new("fast"));
    fast.set_models(vec![model("fast", "quick")]);
    let hung = Arc::new(MockProvider::new("hung"));
    hung.set_list_models_delay(Duration::from_secs(3600));
    let (core, _dir) = core_with(vec![fast, hung.clone()]).await;

    // Every caller of a retrying client gets a prompt answer, the hung
    // provider's fetch is started once.
    for _ in 0..3 {
        let started = Instant::now();
        let routes = list(&core).await;
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!routes.iter().any(|r| r == "hung/mock-model"));
    }
    tokio::task::yield_now().await;
    assert_eq!(hung.list_models_count(), 1, "one in-flight fetch");
}

#[tokio::test]
async fn slow_catalog_is_pushed_as_models_updated_when_it_lands() {
    let fast = Arc::new(MockProvider::new("fast"));
    fast.set_models(vec![model("fast", "quick")]);
    let slow = Arc::new(MockProvider::new("slow"));
    slow.set_models(vec![model("slow", "late")]);
    // Gated, not timed: under a loaded test run a 1.5 s sleep could land before
    // the first reply and make the "not waited for" check meaningless.
    let gate = slow.gate_list_models();
    let (core, dir) = core_with(vec![fast, slow]).await;
    let _session = core
        .open_session(Attach::New {
            cwd: dir.path().to_path_buf(),
            model: Some(ModelRoute::new("fast", "quick")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .expect("open session");
    let mut events = core.subscribe_global();

    let started = Instant::now();
    let first = list(&core).await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the held catalog is not waited for"
    );
    assert!(!first.iter().any(|r| r == "slow/late"));
    gate.add_permits(1);

    let pushed = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match events.recv().await {
                Ok((_, Event::ModelsUpdated { models })) => return Some(models),
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
    .expect("ModelsUpdated after the refresh");
    let routes: Vec<String> = pushed.iter().map(|m| m.route.to_string()).collect();
    assert!(routes.contains(&"slow/late".to_string()), "{routes:?}");
    // And the next plain ListModels already has it.
    assert!(list(&core).await.iter().any(|r| r == "slow/late"));
}
