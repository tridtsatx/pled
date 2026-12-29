use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_plugin::PluginHost;
use pled_harness_plugin::marketplace::{HttpFetcher, Marketplace, cache};
use pled_harness_provider::{
    CompletionRequest, EventStream, Provider, ProviderError, ProviderRegistry,
};
use pled_harness_skills::SkillRegistry;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::protocol::RateWindowInfo;
use pled_harness_types::usage_overview::{ProviderBalanceInfo, UsagePeriod};
use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, Config, Effort, ExecConfig, ModelInfo, ModelRoute,
    SessionId, SessionMeta, Usage,
};

use super::{Core, fetch_provider_live};
use crate::core::CoreDeps;
use crate::core::network::NetworkMode;

struct QuotaMockProvider {
    id: String,
    windows: Result<Option<Vec<RateWindowInfo>>, String>,
    balance: Result<Option<ProviderBalanceInfo>, String>,
    delay: Duration,
}

#[async_trait]
impl Provider for QuotaMockProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Config("unused".into()))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![self.model_info("m1")])
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        ModelInfo {
            route: ModelRoute::new(&self.id, model),
            display_name: model.to_string(),
            ..ModelInfo::default()
        }
    }

    async fn fetch_rate_limits(&self) -> Result<Option<Vec<RateWindowInfo>>, ProviderError> {
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        self.windows.clone().map_err(ProviderError::Config)
    }

    async fn fetch_balance(&self) -> Result<Option<ProviderBalanceInfo>, ProviderError> {
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        self.balance.clone().map_err(ProviderError::Config)
    }
}

fn test_paths(dir: &std::path::Path) -> Paths {
    Paths {
        config_file: dir.join("config.toml"),
        data_dir: dir.join("data"),
        state_dir: dir.join("state"),
        cache_dir: dir.join("cache"),
        runtime_dir: dir.join("run"),
    }
}

async fn make_core(
    dir: &std::path::Path,
    mut config: Config,
    providers: ProviderRegistry,
    network: NetworkMode,
) -> (Arc<Core>, Store) {
    let paths = test_paths(dir);
    let store = Store::open(&dir.join("pled.db")).expect("open store");
    config.providers.entry("quota-ok".to_string()).or_default();
    let deps = CoreDeps {
        config: Arc::new(config),
        paths,
        providers: Arc::new(providers),
        tools: ToolRegistry::default(),
        tasks: TaskManager::new(dir.join("spool"), ExecConfig::default()),
        mcp: McpPool::new(BTreeMap::new(), None, None),
        plugins: Arc::new(PluginHost::new()),
        marketplace: Arc::new(Marketplace::new(
            Arc::new(HttpFetcher::new()),
            dir.join("mkt"),
            dir.join("plugins"),
            cache::DEFAULT_TTL_SECS,
        )),
        store: store.clone(),
        app_version: "test".to_string(),
        skills: Arc::new(SkillRegistry::default()),
    };
    let core = Core::with_network(deps, network).await;
    (core, store)
}

async fn seed_usage(
    store: &Store,
    provider: &str,
    model: &str,
    input: u64,
    output: u64,
    cost: f64,
) {
    let sid = SessionId::generate();
    let route = ModelRoute::new(provider, model);
    let now = pled_harness_types::now_ms();
    let mut meta = SessionMeta::new(
        sid.clone(),
        std::path::PathBuf::from("/tmp/proj"),
        route.clone(),
    );
    meta.created_at_ms = now;
    meta.updated_at_ms = now;
    store.upsert_session(&meta).await.expect("session");

    let agent_id = AgentId::main();
    let info = AgentInfo {
        id: agent_id.clone(),
        name: "main".to_string(),
        kind: AgentKind::Main,
        status: AgentStatus::Idle,
        activity: None,
        started_at_ms: now,
        finished_at_ms: None,
        tokens_in: input,
        tokens_out: output,
        model: route,
        effort: Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    };
    store.upsert_agent(&sid, &info, None).await.expect("agent");
    store
        .add_usage_for_turn(
            &sid,
            &agent_id,
            1,
            Some("turn_1"),
            &Usage {
                input_tokens: input,
                output_tokens: output,
                ..Usage::default()
            },
            Some(cost),
        )
        .await
        .expect("usage");
}

#[tokio::test]
async fn usage_overview_combines_local_rollup_and_live_quotas_and_balances() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut registry = ProviderRegistry::offline();
    registry.insert(Arc::new(QuotaMockProvider {
        id: "quota-ok".to_string(),
        windows: Ok(Some(vec![RateWindowInfo {
            id: "five_hour".to_string(),
            utilization: 0.42,
            resets_at: Some(1_800_000_000),
        }])),
        balance: Ok(Some(ProviderBalanceInfo {
            currency: "USD".to_string(),
            available: Some(12.5),
            total: Some(25.0),
            used: Some(12.5),
            note: None,
        })),
        delay: Duration::ZERO,
    }));

    let (core, store) =
        make_core(dir.path(), Config::default(), registry, NetworkMode::Online).await;
    seed_usage(&store, "quota-ok", "m1", 1000, 200, 0.25).await;

    let overview = core
        .usage_overview(UsagePeriod::Days30, true)
        .await
        .expect("overview");
    assert_eq!(overview.totals.input_tokens, 1000);
    assert_eq!(overview.totals.output_tokens, 200);
    assert_eq!(overview.totals.cost_usd, Some(0.25));

    let row = overview
        .providers
        .iter()
        .find(|r| r.provider == "quota-ok")
        .expect("provider row");
    assert_eq!(row.rate_windows.len(), 1);
    assert_eq!(row.rate_windows[0].id, "five_hour");
    assert_eq!(row.rate_windows[0].utilization, 0.42);
    assert_eq!(row.balance.as_ref().and_then(|b| b.available), Some(12.5));
    assert!(row.quota_error.is_none());
    assert_eq!(row.local.input_tokens, 1000);

    core.shutdown().await;
}

#[tokio::test]
async fn usage_overview_skips_live_fetches_when_isolated() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut registry = ProviderRegistry::offline();
    registry.insert(Arc::new(QuotaMockProvider {
        id: "quota-ok".to_string(),
        windows: Err("must not be called".to_string()),
        balance: Err("must not be called".to_string()),
        delay: Duration::ZERO,
    }));

    let (core, store) = make_core(
        dir.path(),
        Config::default(),
        registry,
        NetworkMode::Isolated { relay: None },
    )
    .await;
    seed_usage(&store, "quota-ok", "m1", 500, 100, 0.1).await;

    // Even if refresh_quotas=true reaches usage_overview directly, Isolated skips live probes.
    let overview = core
        .usage_overview(UsagePeriod::AllTime, true)
        .await
        .expect("overview");
    assert_eq!(overview.totals.input_tokens, 500);
    let row = overview
        .providers
        .iter()
        .find(|r| r.provider == "quota-ok")
        .expect("provider row");
    assert!(row.rate_windows.is_empty());
    assert!(row.balance.is_none());
    assert!(row.quota_error.is_none());

    core.shutdown().await;
}

#[tokio::test]
async fn fetch_provider_live_isolates_errors_and_timeouts() {
    let slow: Arc<dyn Provider> = Arc::new(QuotaMockProvider {
        id: "slow".to_string(),
        windows: Ok(None),
        balance: Ok(None),
        delay: Duration::from_millis(200),
    });
    let timed_out = fetch_provider_live("slow", slow, Duration::from_millis(20)).await;
    let err = timed_out.quota_error.expect("timeout error");
    assert!(err.contains("quotas: timed out"), "{err}");
    assert!(err.contains("balance: timed out"), "{err}");

    let failing: Arc<dyn Provider> = Arc::new(QuotaMockProvider {
        id: "failing".to_string(),
        windows: Err("boom".to_string()),
        balance: Ok(Some(ProviderBalanceInfo {
            currency: "USD".to_string(),
            available: Some(1.0),
            total: None,
            used: None,
            note: None,
        })),
        delay: Duration::ZERO,
    });
    let partial = fetch_provider_live("failing", failing, Duration::from_secs(1)).await;
    assert_eq!(partial.balance.and_then(|b| b.available), Some(1.0));
    assert!(
        partial
            .quota_error
            .as_deref()
            .is_some_and(|m| m.contains("boom"))
    );
}

#[test]
fn apply_api_estimates_subtracts_priced_unbilled_and_resorts() {
    use pled_harness_store::{LocalProviderRollup, RouteUsageBucket};
    use pled_harness_types::{ModelUsageRow, ProjectUsageRow, UsageRollup};

    let ref_index = pled_harness_provider::reference::ReferenceIndex::parse(
        r#"{"openai":{"id":"openai","name":"OpenAI","models":{"gpt-4o":{"id":"gpt-4o","name":"GPT-4o","cost":{"input":2.5,"output":10,"cache_read":1.25}}}}}"#
            .as_bytes(),
    )
    .expect("ref index");
    let (provider, model) = ("openai", "gpt-4o");
    let route = format!("{provider}/{model}");

    let mut totals = UsageRollup {
        input_tokens: 1_000_000,
        output_tokens: 100_000,
        requests: 10,
        // Includes 5 unpriced requests outside day_routes (e.g. truncated past LIMIT 8000).
        unpriced_requests: 8,
        ..UsageRollup::default()
    };
    let mut providers = vec![LocalProviderRollup {
        provider: provider.to_string(),
        totals: UsageRollup {
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            requests: 3,
            unpriced_requests: 3,
            ..UsageRollup::default()
        },
    }];
    let mut models = vec![
        ModelUsageRow {
            route: "devin/swe-2-1".to_string(),
            provider: "devin".to_string(),
            model: "swe-2-1".to_string(),
            totals: UsageRollup {
                input_tokens: 2_000_000,
                output_tokens: 200_000,
                requests: 5,
                unpriced_requests: 5,
                ..UsageRollup::default()
            },
        },
        ModelUsageRow {
            route: route.clone(),
            provider: provider.to_string(),
            model: model.to_string(),
            totals: UsageRollup {
                input_tokens: 1_000_000,
                output_tokens: 100_000,
                requests: 3,
                unpriced_requests: 3,
                ..UsageRollup::default()
            },
        },
    ];
    let mut projects = vec![
        ProjectUsageRow {
            cwd: "/a".to_string(),
            sessions: 1,
            totals: UsageRollup {
                input_tokens: 2_000_000,
                requests: 5,
                unpriced_requests: 5,
                ..UsageRollup::default()
            },
        },
        ProjectUsageRow {
            cwd: "/b".to_string(),
            sessions: 1,
            totals: UsageRollup {
                input_tokens: 1_000_000,
                output_tokens: 100_000,
                requests: 3,
                unpriced_requests: 3,
                ..UsageRollup::default()
            },
        },
    ];
    let day_routes = vec![RouteUsageBucket {
        day: "2026-12-29".to_string(),
        cwd: String::new(),
        route: route.clone(),
        provider: provider.to_string(),
        model: model.to_string(),
        totals: UsageRollup {
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            requests: 3,
            unpriced_requests: 3,
            ..UsageRollup::default()
        },
        unbilled_input: 1_000_000,
        unbilled_output: 100_000,
        unbilled_cache_read: 0,
        unbilled_cache_write: 0,
    }];
    let project_routes = vec![RouteUsageBucket {
        day: String::new(),
        cwd: "/b".to_string(),
        route: route.clone(),
        provider: provider.to_string(),
        model: model.to_string(),
        totals: UsageRollup {
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            requests: 3,
            unpriced_requests: 3,
            ..UsageRollup::default()
        },
        unbilled_input: 1_000_000,
        unbilled_output: 100_000,
        unbilled_cache_read: 0,
        unbilled_cache_write: 0,
    }];

    super::apply_api_estimates(
        &mut totals,
        &mut providers,
        &mut models,
        &mut projects,
        &mut [],
        &day_routes,
        &project_routes,
        &[],
        Some(&ref_index),
    );
    assert!(totals.estimated_api_cost_usd.is_some_and(|v| v > 0.0));
    assert_eq!(totals.unpriced_requests, 5);
    assert_eq!(providers[0].totals.unpriced_requests, 0);
    assert_eq!(models[0].route, route, "priced model must sort first");
    assert_eq!(projects[0].cwd, "/b", "priced project must sort first");
}
