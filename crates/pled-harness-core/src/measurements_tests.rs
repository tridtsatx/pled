use super::*;
use crate::session_usage::SideRequest;
use crate::turn::external::usage::ExternalUsage;
use pled_harness_types::{PriceStep, PriceSteps, Pricing, Usage};
use serde_json::Value;

pub(crate) fn records(path: &std::path::Path) -> Vec<Value> {
    let mut bytes = Vec::new();
    pled_harness_store::measurements::export(path, &mut bytes).unwrap();
    serde_json::Deserializer::from_slice(&bytes)
        .into_iter()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test]
async fn measurements_preserve_steps_and_cheap_title_after_resume() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("cost.db");
    let core = build_test_core_with(
        Store::open(&path).unwrap(),
        &tmp,
        Arc::new(MockProvider::new("mock")),
        |cfg| {
            cfg.pricing.insert(
                "main-model".into(),
                Pricing {
                    input_per_m: 2.0,
                    cache_read_per_m: Some(0.1),
                    steps: PriceSteps::from_steps([PriceStep {
                        above_input_tokens: 272_000,
                        input_per_m: 4.0,
                        cache_read_per_m: Some(0.2),
                        ..Default::default()
                    }]),
                    ..Default::default()
                },
            );
            cfg.pricing.insert(
                "cheap".into(),
                Pricing {
                    input_per_m: 0.1,
                    ..Default::default()
                },
            );
        },
    )
    .await;
    let route = ModelRoute::new("mock", "main-model");
    let id = core
        .open_session(Attach::New {
            cwd: tmp.path().into(),
            model: Some(route.clone()),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let mut meter = ExternalUsage::new(&session, &main, &route, true);
    for (input_tokens, cache_read_tokens) in
        [(300_000, 250_000), (150_000, 125_000), (150_000, 125_000)]
    {
        meter.start(None, std::time::Instant::now()).await;
        meter.observe(Usage {
            input_tokens,
            cache_read_tokens,
            ..Default::default()
        });
        meter.end(std::time::Instant::now()).await;
    }
    let usage = meter.finish(Usage::default()).await;
    let turn = TurnId::generate();
    session
        .record_usage(&main.id(), &turn, 1, usage, 0)
        .await
        .unwrap();
    session
        .record_usage(&main.id(), &turn, 1, usage, 0)
        .await
        .unwrap();
    session
        .record_side_request(
            &main,
            &ModelRoute::new("mock", "cheap"),
            Usage {
                input_tokens: 1000,
                ..Default::default()
            },
            SideRequest::Title,
            crate::measurements::Observation::reported(Duration::from_millis(17)),
        )
        .await;
    core.close_session(&id).await;
    core.open_session(Attach::Resume {
        session: id.clone(),
    })
    .await
    .unwrap();
    let restored = core.session(&id).unwrap();
    let (totals, count) = restored.store.usage_with_requests(&id).await.unwrap();
    assert_eq!(
        (count, totals.input, totals.cache_read),
        (4, 601_000, 500_000)
    );
    let calls = records(&path);
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0]["kind"], "turn");
    assert_eq!(calls[0]["transport"], "loop");
    assert_eq!(calls[0]["requests"], 1);
    assert_eq!(calls[0]["price_tier"], 272_000);
    assert_eq!(calls[0]["cost_usd"], 0.25);
    assert_eq!(calls[1]["price_tier"], 0);
    assert_eq!(
        calls[1]["cost_usd"].as_f64().unwrap() + calls[2]["cost_usd"].as_f64().unwrap(),
        0.125
    );
    assert_eq!(calls[3]["route"], "mock/cheap");
    assert_eq!(calls[3]["kind"], "title");
    assert_eq!(calls[3]["price_source"], "api");
    assert_eq!(calls[3]["duration_ms"], 17);
    assert_eq!(calls[3]["estimated"], false);
    let sum: f64 = calls.iter().map(|r| r["cost_usd"].as_f64().unwrap()).sum();
    assert!((sum - 0.3751).abs() < 1e-10);
    assert_eq!(Some(sum), restored.snapshot().usage.cost_usd);

    // A turn recovered without its request boundaries must not pick the current tariff.
    let remainder = Usage {
        input_tokens: 300_000,
        ..Default::default()
    };
    restored
        .record_usage(&main.id(), &TurnId::generate(), 2, remainder, 0)
        .await
        .unwrap();
    let rows = records(&path);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[4]["kind"], "unattributed");
    assert_eq!(rows[4]["route"], "unknown");
    assert_eq!(rows[4]["requests"], 0);
    assert_eq!(rows[4]["input"], 300_000);
    assert_eq!(rows[4]["estimated"], true);
    assert!(rows[4]["price_tier"].is_null() && rows[4]["cost_usd"].is_null());
    let (totals, count) = restored.store.usage_with_requests(&id).await.unwrap();
    assert_eq!(
        (count, totals.unpriced_requests, totals.cost_usd),
        (4, 1, Some(sum))
    );
}

#[tokio::test]
async fn measurements_preserve_reference_prices_without_charging_the_plan() {
    let (core, _, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let route = ModelRoute::new("mock", "plan");
    session.providers.catalog_cache().seed_memory_cache(
        "mock",
        pled_harness_types::now_ms() / 1000,
        vec![pled_harness_types::ModelInfo {
            route: route.clone(),
            price_kind: pled_harness_types::PriceKind::PlanReference,
            pricing: Some(Pricing {
                input_per_m: 2.0,
                ..Default::default()
            }),
            ..Default::default()
        }],
    );
    let usage = Usage {
        input_tokens: 10_000,
        ..Default::default()
    };
    let observation = crate::measurements::Observation {
        estimated: true,
        ..crate::measurements::Observation::reported(Duration::from_secs(2))
    };
    let call = session.measure_call(&route, usage, "summary", true, observation);
    assert_eq!(call.price_source, "reference");
    assert_eq!(call.cost_usd, Some(0.02));
    assert!(call.estimated);
    let mut entry = pled_harness_store::queries::UsageEntry::default();
    assert_eq!(entry.add_measured(usage, call), None);
    assert_eq!((entry.requests, entry.unpriced_requests), (1, 1));
    let unknown = session.measure_call(
        &ModelRoute::new("mock", "missing"),
        usage,
        "ping",
        true,
        observation,
    );
    assert_eq!(
        (unknown.price_source, unknown.price_tier, unknown.cost_usd),
        ("unknown", None, None)
    );
}

#[tokio::test]
async fn measurements_record_the_decision_even_when_no_cut_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("decisions.db");
    let core = build_test_core_with(
        Store::open(&path).unwrap(),
        &tmp,
        Arc::new(MockProvider::new("mock")),
        |cfg| {
            cfg.pricing.insert(
                "mock-model".into(),
                Pricing {
                    input_per_m: 1.0,
                    ..Default::default()
                },
            );
            let p = &mut cfg.profiles;
            for tier in [&mut p.frontier, &mut p.standard, &mut p.flash, &mut p.nano] {
                tier.pruning = Some(pled_harness_types::config::PruningKind::ModelMarks);
            }
        },
    )
    .await;
    let route = ModelRoute::new("mock", "mock-model");
    let id = core
        .open_session(Attach::New {
            cwd: tmp.path().into(),
            model: Some(route.clone()),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    main.history.lock().unwrap().push(Message::user("hello"));
    crate::economy::at_turn_start(
        &session,
        &main,
        &route,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    let rows = records(&path);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["type"], "decision");
    assert_eq!(row["chosen"], "keep");
    assert_eq!(row["executed"], "keep");
    assert_eq!(row["expected_difference"], 0.0);
    assert_eq!(row["available_prefix"], 0);
    assert!(row["context"].as_u64().unwrap() > 0);
    assert!(row["horizon"].as_u64().unwrap() > 0);
    assert!(row["lambda"].is_number() && row["growth"].is_number());
    let sent = pled_harness_provider::CompletionRequest {
        messages: main.history.lock().unwrap().for_request(),
        ..Default::default()
    };
    crate::economy::note_request(&main, &route, &sent);

    main.history.lock().unwrap().push(Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolUse {
            id: CallId::new("big"),
            name: "grep".into(),
            input: serde_json::json!({"pattern":"row"}),
        }],
    ));
    main.history.lock().unwrap().push(Message::tool_result(
        CallId::new("big"),
        "row\n".repeat(2000),
        false,
    ));
    main.economy
        .lock(main.compaction_generation())
        .mark([CallId::new("big")]);
    crate::economy::at_turn_start(
        &session,
        &main,
        &route,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    let rows = records(&path);
    assert_eq!(rows.len(), 2);
    let row = &rows[1];
    assert_eq!(row["type"], "decision");
    assert_eq!(row["chosen"], "cut");
    assert_eq!(row["executed"], "cut");
    assert_eq!(row["results"], 1);
    assert_eq!(row["available_prefix"], sent.estimate_input_tokens());
    assert!(row["freed"].as_u64().unwrap() > 0);
    assert!(row["rewrite"].is_number());
    assert!(row["expected_difference"].as_f64().unwrap() < 0.0);
    assert_eq!(row["expected_difference"], row["cut_minus_keep"]);
}
