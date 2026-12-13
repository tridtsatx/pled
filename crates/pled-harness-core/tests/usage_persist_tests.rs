//! C7: a finished turn's usage is persisted, so `usage_totals` survives a restart.

use std::sync::Arc;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_core::core::{Core, CoreDeps};
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{Attach, Config, Event, ModelRoute, Pricing, Request, TurnStop};

#[tokio::test(flavor = "multi_thread")]
async fn usage_rows_are_written_per_turn() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let tasks = TaskManager::new(tmp.path().to_path_buf(), Default::default());
    let mock = Arc::new(MockProvider::new("mock"));
    let mut reg = ProviderRegistry::empty();
    reg.insert(mock.clone());
    reg.set_default_route(Some(ModelRoute {
        provider: "mock".into(),
        model: "mock-model".into(),
    }));
    let mut config = Config::default();
    config.provider.default = Some("mock/mock-model".to_string());
    config.session.title_model = Some("mock/title".into());
    for (model, input_per_m) in [("mock-model", 1.0), ("title", 5.0)] {
        config.pricing.insert(
            model.into(),
            Pricing {
                input_per_m,
                ..Default::default()
            },
        );
    }
    let paths = Paths::under(tmp.path());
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
    let core = Core::new(deps).await;
    let sid = core
        .open_session(Attach::New {
            cwd: tmp.path().to_path_buf(),
            model: Some(ModelRoute {
                provider: "mock".into(),
                model: "mock-model".into(),
            }),
            effort: None,
            mode: None,
        })
        .await
        .unwrap();
    let mut rx = core.subscribe(&sid).unwrap();

    let mut published = None;
    for n in 0..2 {
        mock.push(MockResponse::Text(format!(
            "answer {n} {}",
            "界".repeat(3000)
        )));
        if n == 0 {
            // A paid but unusable title triggers a second, differently priced call.
            mock.push(MockResponse::Text("x".repeat(60)));
            mock.push(MockResponse::Text("Usage test".into()));
        }
        core.handle(
            &sid,
            Request::UserMessage {
                text: format!("question {n} {}", "я".repeat(3000)),
                images: Vec::new(),
                message_id: None,
                attachments: Vec::new(),
            },
        )
        .await;
        let wait = tokio::time::timeout(Duration::from_secs(5), async {
            let mut ended = false;
            let mut named = n != 0;
            while !ended || !named {
                match rx.recv().await.unwrap().1 {
                    Event::TurnEnded { stop, .. } => {
                        assert_eq!(stop, TurnStop::Completed);
                        ended = true;
                    }
                    Event::SessionUpdated(meta) if meta.name.as_deref() == Some("Usage test") => {
                        named = true
                    }
                    Event::UsageUpdated(usage) => published = Some(usage),
                    _ => {}
                }
            }
        });
        wait.await.expect("turn did not finish");
    }

    let requests = mock.requests();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[1].model, "title");
    assert_eq!(requests[2].model, "mock-model");
    for req in &requests[1..3] {
        let input = req.messages[0].text();
        assert!(input.len() < 4200 && input.contains("question 0") && input.contains("answer 0"));
    }
    let session = core.session(&sid).unwrap();
    let db = session.store.usage_totals(&sid).await.unwrap();
    assert_eq!(session.main_agent().unwrap().info().tokens_in, 200);
    core.close_session(&sid).await;
    core.open_session(Attach::Resume {
        session: sid.clone(),
    })
    .await
    .unwrap();
    let resumed = core.session(&sid).unwrap();
    for totals in [
        published.unwrap(),
        session.snapshot().usage,
        db,
        resumed.snapshot().usage,
    ] {
        assert_eq!((totals.turns, totals.warm_pings), (2, 0));
        assert_eq!((totals.input, totals.output), (400, 80));
        assert!((totals.cost_usd.unwrap() - 0.0008).abs() < 1e-12);
    }
    for s in [&session, &resumed] {
        let report = s.accounting.report();
        assert_eq!(report.requests_seen(), 4);
        assert_eq!((report.reported_input, report.reported_output), (400, 80));
    }
}
