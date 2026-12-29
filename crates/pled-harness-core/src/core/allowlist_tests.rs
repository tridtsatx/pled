use std::collections::BTreeMap;
use std::sync::Arc;

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::MockProvider;
use pled_harness_store::Store;
use pled_harness_tools::{AgentSpec, ToolRegistry};
use pled_harness_types::{Attach, Config, ModelInfo, ModelKind, ModelRoute, Reply, Request};

use crate::core::{Core, CoreDeps};

fn make_model(provider: &str, model: &str, name: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        display_name: name.to_owned(),
        context_window: None,
        supports_reasoning: false,
        supports_vision: false,
        supported_efforts: None,
        pricing: None,
        max_output: None,
        kind: ModelKind::Chat,
        intelligence: None,
        tokens_per_sec: None,
        measured_tps: None,
        tier: None,
        tier_estimated: false,
        privacy: Default::default(),
        price_kind: Default::default(),
        promo: None,
        ..Default::default()
    }
}

async fn core_with_allowlist(allowed: Vec<String>) -> (Arc<Core>, tempfile::TempDir) {
    let temp_dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let tasks = TaskManager::new(temp_dir.path().to_path_buf(), Default::default());

    let mut config = Config::default();
    config.provider.default = Some("devin/swe-2-1".to_string());
    config.provider.allowed_models = allowed;

    let reg_paths = pled_harness_config::Paths::under(temp_dir.path());
    let mut reg =
        ProviderRegistry::from_config_with_paths(&config, &BTreeMap::new(), None, &reg_paths)
            .unwrap();
    let devin = Arc::new(MockProvider::new("devin"));
    devin.set_models(vec![
        make_model("devin", "swe-2-1", "SWE 2.1"),
        make_model("devin", "claude-4-sonnet", "Claude 4 Sonnet"),
    ]);
    let opencode = Arc::new(MockProvider::new("opencode"));
    opencode.set_models(vec![make_model("opencode", "big-pickle", "Big Pickle")]);
    reg.insert(devin);
    reg.insert(opencode);
    reg.set_default_route(Some(ModelRoute::new("devin", "swe-2-1")));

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

#[tokio::test]
async fn allowlist_filters_catalog_and_refuses_disallowed_selection_and_subagents() {
    let (core, dir) = core_with_allowlist(vec!["devin/swe-2-1".into()]).await;

    // 1. Both ListModels and RefreshModels expose only devin/swe-2-1 (no OpenCode Zen).
    for req in [Request::ListModels, Request::RefreshModels] {
        let Reply::Models { models } = core.handle_global(&req).await.expect("models reply") else {
            panic!("expected Reply::Models");
        };
        let routes: Vec<String> = models.into_iter().map(|m| m.route.to_string()).collect();
        assert_eq!(routes, vec!["devin/swe-2-1"]);
    }

    // 2. Opening a session with a disallowed model fails with a clear allowlist error.
    let err = core
        .open_session(Attach::New {
            cwd: dir.path().to_path_buf(),
            model: Some(ModelRoute::new("opencode", "big-pickle")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("allowed_models"), "{err}");
    assert!(err.contains("opencode/big-pickle"), "{err}");

    // 3. Opening a session with the allowed model succeeds; switching or spawning a disallowed model fails.
    let sid = core
        .open_session(Attach::New {
            cwd: dir.path().to_path_buf(),
            model: Some(ModelRoute::new("devin", "swe-2-1")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = core.session(&sid).expect("session");

    let set_err = session
        .set_model(ModelRoute::new("devin", "claude-4-sonnet"))
        .await
        .unwrap_err()
        .to_string();
    assert!(set_err.contains("allowed_models"), "{set_err}");

    let spawn_err = session
        .spawn_agent(AgentSpec {
            name: Some("worker".into()),
            prompt: "hi".into(),
            model: Some(ModelRoute::new("opencode", "big-pickle")),
            effort: None,
            tools: None,
            exclude_tools: None,
            fork: false,
        })
        .await
        .unwrap_err()
        .to_string();
    assert!(spawn_err.contains("allowed_models"), "{spawn_err}");
}
