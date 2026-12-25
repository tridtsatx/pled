use std::collections::HashSet;

use pled_harness_types::{CallId, ContentBlock, Message, ModelRoute, Role};

use crate::session::session_tests::setup_test_session_with;

/// A cut is recorded where every cut goes through (`stub_results`), and a route that
/// rejects stale reasoning (Anthropic, from the priors table) gets the wire index to drop
/// it from; a route that loses nothing gets none.
#[tokio::test(flavor = "multi_thread")]
async fn a_cut_sets_the_history_cut_only_where_the_provider_rejects_stale_reasoning() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    {
        let mut hist = agent.history.lock().unwrap();
        hist.push(Message::user("go"));
        hist.push(Message::new(
            Role::Assistant,
            vec![ContentBlock::ToolUse {
                id: CallId::new("g1"),
                name: "grep".to_string(),
                input: serde_json::json!({"pattern": "x"}),
            }],
        ));
        hist.push(Message::tool_result(
            CallId::new("g1"),
            "hit\n".repeat(2_000),
            false,
        ));
        hist.push(Message::assistant_text("done"));
    }
    let targets: HashSet<CallId> = [CallId::new("g1")].into_iter().collect();
    let stubbed = crate::context_breakdown::stub_results(&session, &agent, &targets).await;
    assert_eq!(stubbed.results, 1);

    let wire = agent.history.lock().unwrap().for_request();
    let result_at = wire
        .iter()
        .position(|m| m.role == Role::Tool)
        .expect("the stubbed result is on the wire");
    let anthropic = ModelRoute::new("anthropic", "claude-opus-5-5");
    assert_eq!(
        super::mid_edit_point(&session, &agent, &anthropic, &wire),
        Some(result_at)
    );
    let mock = ModelRoute::new("mock", "mock-model");
    assert_eq!(super::mid_edit_point(&session, &agent, &mock, &wire), None);
}

fn priced(input: f64, output: f64, read: f64, write: f64) -> pled_harness_types::Pricing {
    pled_harness_types::Pricing {
        input_per_m: input,
        output_per_m: output,
        cache_read_per_m: Some(read),
        cache_write_per_m: Some(write),
        ..Default::default()
    }
}

/// The compaction role's cheaper model reads a cold transcript; the agent's own model
/// reads its warm prompt at the cache price. Which is cheaper depends on the prices
/// (and on the wait for a cold prefill), not on the role.
#[tokio::test(flavor = "multi_thread")]
async fn the_summary_goes_where_the_formula_says_it_is_cheaper() {
    let hot = ModelRoute::new("mock", "mock-model");
    let cold = ModelRoute::new("mock", "mock-flash");
    let setup = |agent: pled_harness_types::Pricing, flash: pled_harness_types::Pricing, wait| {
        move |cfg: &mut pled_harness_types::Config| {
            cfg.pricing.insert("mock-model".to_string(), agent);
            cfg.pricing.insert("mock-flash".to_string(), flash);
            cfg.context.economy.time_weight = wait;
        }
    };
    let cheaper = |session: &crate::session::Session| {
        let quote = |route, input, reusable| super::cost::Summary {
            rates: super::route_rates(session, route).unwrap(),
            input,
            reusable,
            output: 4_000,
        };
        let weights = super::weights(session);
        quote(&hot, 150_000, 150_000).cost(weights, 1.0)
            < quote(&cold, 140_000, 0).cost(weights, 0.0)
    };
    // Sonnet-like over a Haiku-like flash: 150K read at 0.3 beats 140K written at 1.25.
    let (core, _mock, _tmp, id) = setup_test_session_with(setup(
        priced(3.0, 15.0, 0.3, 3.75),
        priced(1.0, 5.0, 0.1, 1.25),
        0.0,
    ))
    .await;
    let session = core.session(&id).unwrap();
    assert!(cheaper(&session));
    // Qwen 4 Max-like over a very cheap flash: the cold transcript costs less money...
    let qwen = priced(1.413, 4.24, 0.071, 1.767);
    let flash = priced(0.05, 0.4, 0.01, 0.05);
    let (core, _mock, _tmp, id) = setup_test_session_with(setup(qwen, flash, 0.0)).await;
    let session = core.session(&id).unwrap();
    assert!(!cheaper(&session));
    // ...but not once the user's wait for its 140K-token prefill is priced in.
    let (core, _mock, _tmp, id) = setup_test_session_with(setup(qwen, flash, 0.01)).await;
    let session = core.session(&id).unwrap();
    assert!(cheaper(&session));
}

/// A measured loss only applies when the active provider actually replays reasoning.
#[tokio::test(flavor = "multi_thread")]
async fn a_cut_loses_reasoning_only_on_a_wire_that_sends_it_back() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let plan = ModelRoute::new("alibaba-token-plan", "qwen4-max");
    assert_eq!(
        session.cache_profile(&plan).mid_edit,
        pled_harness_types::MidEditLoss::SilentDrop
    );
    assert_eq!(
        super::reasoning_loss(&session, &plan),
        pled_harness_types::MidEditLoss::None
    );
    let mut cfg = pled_harness_types::Config::default();
    cfg.providers.insert(
        plan.provider.clone(),
        pled_harness_provider::find_builtin(&plan.provider)
            .unwrap()
            .to_config(),
    );
    session
        .providers
        .reload(&cfg, &Default::default(), None)
        .unwrap();
    assert_eq!(
        super::reasoning_loss(&session, &plan),
        pled_harness_types::MidEditLoss::SilentDrop
    );
    let mock = ModelRoute::new("mock", "mock-model");
    assert_eq!(
        super::reasoning_loss(&session, &mock),
        pled_harness_types::MidEditLoss::None
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn devin_models_use_proxy_tariff_for_economy_without_billing_usd() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let devin = ModelRoute::new("devin", "swe-2-1");
    let rates = super::route_rates(&session, &devin).expect("devin gets proxy rates");
    assert_eq!(
        rates.tariff.billing(),
        pled_harness_types::BillingUnit::Unknown
    );
    assert!(matches!(rates.tariff, super::cost::Tariff::Proxy(_)));
    assert_eq!(session.billing_pricing(&devin), None);

    let mock = ModelRoute::new("mock", "mock-model");
    assert_eq!(super::route_rates(&session, &mock), None);
}
