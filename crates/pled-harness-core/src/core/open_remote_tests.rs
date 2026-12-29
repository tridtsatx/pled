use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::{MockProvider, ProviderRegistry};
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{Attach, Config, Mode, ModelInfo, ModelKind, ModelRoute};

use crate::core::{Core, CoreDeps};
use crate::path_read::Caller;

async fn test_core_with_config(root: &std::path::Path, mut cfg: Config) -> Arc<Core> {
    let paths = Paths::under(root);
    cfg.provider.default = Some("mock/m".to_owned());
    let mut reg =
        ProviderRegistry::from_config_with_paths(&cfg, &BTreeMap::new(), None, &paths).unwrap();
    let mock = Arc::new(MockProvider::new("mock"));
    mock.set_models(vec![ModelInfo {
        route: ModelRoute::new("mock", "m"),
        display_name: "M".to_owned(),
        kind: ModelKind::Chat,
        ..Default::default()
    }]);
    reg.insert(mock);
    reg.set_default_route(Some(ModelRoute::new("mock", "m")));
    Core::new(CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(cfg),
        paths,
        providers: Arc::new(reg),
        tools: ToolRegistry::new(),
        tasks: TaskManager::new(root.join("tasks"), Default::default()),
        mcp: McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: Store::open_in_memory().unwrap(),
        app_version: "test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    })
    .await
}

async fn test_core(root: &std::path::Path) -> Arc<Core> {
    test_core_with_config(root, Config::default()).await
}

#[tokio::test]
async fn remote_attach_is_confined_to_existing_workspaces_and_blocks_bypass() {
    let tmp = tempfile::tempdir().unwrap();
    let workspace = tmp.path().join("workspace");
    let sub = workspace.join("sub");
    let outside = tmp.path().join("outside");
    let secret_dir = workspace.join(".ssh");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&secret_dir).unwrap();

    let core = test_core(tmp.path()).await;

    // Root is always denied for remote callers.
    assert!(
        core.open_attached_from(
            Attach::New {
                cwd: PathBuf::from("/"),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            Caller::Remote,
        )
        .await
        .is_err()
    );
    // Without an existing session, remote cannot open arbitrary directories.
    assert!(
        core.open_attached_from(
            Attach::Latest {
                cwd: workspace.clone(),
            },
            Caller::Remote,
        )
        .await
        .is_err()
    );

    // Local user opens the workspace session.
    let (_sid, lease) = core
        .open_attached_from(
            Attach::New {
                cwd: workspace.clone(),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            Caller::Local,
        )
        .await
        .unwrap();
    core.release_lease(&lease);

    // Remote may open inside the existing workspace, never outside, never secret dir, never Bypass.
    assert!(
        core.open_attached_from(
            Attach::New {
                cwd: sub,
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            Caller::Remote,
        )
        .await
        .is_ok()
    );
    assert!(
        core.open_attached_from(
            Attach::New {
                cwd: outside,
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            Caller::Remote,
        )
        .await
        .is_err()
    );
    assert!(
        core.open_attached_from(
            Attach::New {
                cwd: secret_dir,
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            Caller::Remote,
        )
        .await
        .is_err()
    );
    // Remote may open inside the existing workspace (including Bypass), never outside or secret dir.
    assert!(
        core.open_attached_from(
            Attach::New {
                cwd: workspace,
                model: None,
                effort: None,
                mode: Some(Mode::Bypass),
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            Caller::Remote,
        )
        .await
        .is_ok()
    );
}

#[tokio::test]
async fn remote_attach_allows_configured_allowed_roots_but_rejects_secrets_and_outside() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed = tmp.path().join("allowed");
    let nested = allowed.join("project");
    let secret = allowed.join(".ssh");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir_all(&secret).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let mut cfg = Config::default();
    cfg.remote.allowed_roots = vec![allowed.clone()];
    let core = test_core_with_config(tmp.path(), cfg).await;

    assert!(core.authorize_remote_cwd(&allowed).await.is_ok());
    assert!(core.authorize_remote_cwd(&nested).await.is_ok());
    assert!(core.authorize_remote_cwd(&secret).await.is_err());
    assert!(core.authorize_remote_cwd(&outside).await.is_err());
    assert!(
        core.authorize_remote_cwd(&PathBuf::from("/"))
            .await
            .is_err()
    );
    assert!(
        core.authorize_remote_cwd(&allowed.join("missing"))
            .await
            .is_err()
    );
}
