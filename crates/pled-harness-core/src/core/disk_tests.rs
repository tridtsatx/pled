//! The `Disk*` requests answer with a fresh scan; an action's outcome rides in `message`.

use std::path::Path;
use std::sync::Arc;

use pled_harness_config::Paths;
use pled_harness_config::logging::rotated_path;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{Config, DiskUsage, Reply, Request};

use crate::core::{Core, CoreDeps};

async fn core_in(root: &Path) -> Arc<Core> {
    let paths = Paths::under(root);
    let deps = CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(Config::default()),
        paths,
        providers: Arc::new(ProviderRegistry::empty()),
        tools: ToolRegistry::new(),
        tasks: TaskManager::new(root.join("tasks"), Default::default()),
        mcp: McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: Store::open_in_memory().expect("store"),
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    Core::new(deps).await
}

fn put(path: &Path, bytes: usize) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, vec![1u8; bytes]).expect("write");
}

async fn ask(core: &Core, request: Request) -> DiskUsage {
    match core.handle_global(&request).await {
        Some(Reply::DiskUsage(usage)) => *usage,
        other => panic!("expected Reply::DiskUsage, got {other:?}"),
    }
}

fn bytes_of(usage: &DiskUsage, id: &str) -> u64 {
    usage
        .categories
        .iter()
        .find(|c| c.id == id)
        .map_or(0, |c| c.bytes)
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_measures_the_daemons_own_dirs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    put(&paths.cache_dir.join("catalog.json"), 8_000);
    put(&paths.daemon_log(), 3_000);
    let core = core_in(dir.path()).await;
    let usage = ask(&core, Request::DiskUsage).await;
    assert!(bytes_of(&usage, "cache") >= 8_000);
    assert!(bytes_of(&usage, "logs") >= 3_000);
    assert!(bytes_of(&usage, "program") > 0, "the test binary itself");
    assert_eq!(usage.message, None);
    assert!(usage.disk_bytes.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn clear_cache_empties_it_when_idle_and_reports_what_it_freed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    put(&paths.cache_dir.join("catalog.json"), 8_000);
    put(&paths.db_file(), 100);
    let core = core_in(dir.path()).await;
    let usage = ask(&core, Request::DiskClearCache).await;
    assert_eq!(bytes_of(&usage, "cache"), 0);
    assert!(
        usage
            .message
            .as_deref()
            .is_some_and(|m| m.starts_with("Cache: freed"))
    );
    assert!(paths.db_file().exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_old_logs_keeps_the_live_ones() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    put(&paths.daemon_log(), 100);
    put(&rotated_path(&paths.daemon_log()), 5_000);
    let core = core_in(dir.path()).await;
    let usage = ask(&core, Request::DiskDeleteOldLogs).await;
    assert!(paths.daemon_log().exists());
    assert!(!rotated_path(&paths.daemon_log()).exists());
    assert_eq!(usage.reclaimable("logs"), 0);
    assert!(
        usage
            .message
            .as_deref()
            .is_some_and(|m| m.starts_with("Old logs: freed"))
    );
}
