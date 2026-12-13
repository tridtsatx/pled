//! The meter's window follows the route: seeded at open, re-published on a
//! model switch.

use pled_harness_provider::mock::MockResponse;
use pled_harness_types::{Event, Message, ModelRoute};

use crate::session::session_tests::setup_test_session_with;

#[tokio::test]
async fn catalog_only_prices_agree_with_the_forecast_but_references_are_not_cash() {
    use pled_harness_types::{ModelInfo, PriceKind, Pricing, Usage};
    let (core, _, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let route = ModelRoute::new("mock", "catalog-only");
    let price = Pricing {
        input_per_m: 10.0,
        ..Default::default()
    };
    let usage = Usage {
        input_tokens: 100_000,
        ..Default::default()
    };
    for (kind, source, billed) in [
        (PriceKind::Api, "api", Some(1.0)),
        (PriceKind::PlanReference, "reference", None),
    ] {
        session.providers.catalog_cache().seed_memory_cache(
            "mock",
            pled_harness_types::now_ms() / 1000,
            vec![ModelInfo {
                route: route.clone(),
                price_kind: kind,
                pricing: Some(price),
                ..Default::default()
            }],
        );
        let tariff = crate::economy::route_rates(&session, &route)
            .unwrap()
            .tariff;
        assert_eq!(
            tariff.billing() == pled_harness_types::BillingUnit::Money,
            kind == PriceKind::Api
        );
        let call = session.measure_call(
            &route,
            usage,
            "turn",
            true,
            crate::measurements::Observation::reported(std::time::Duration::ZERO),
        );
        assert_eq!((call.price_source, call.cost_usd), (source, Some(1.0)));
        let mut entry = pled_harness_store::queries::UsageEntry::default();
        assert_eq!(entry.add_measured(usage, call), billed);
    }
}

#[tokio::test]
async fn an_unattributed_remainder_is_not_one_request_on_the_current_model() {
    use pled_harness_types::{Pricing, TurnId, Usage};
    let (core, _, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.pricing.insert(
            "mock-model".into(),
            Pricing {
                input_per_m: 1.0,
                ..Default::default()
            },
        );
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let usage = Usage {
        input_tokens: 200_000,
        ..Default::default()
    };
    session
        .record_usage(&agent.id(), &TurnId::generate(), 1, usage, 0)
        .await
        .unwrap();
    let (stored, requests) = session.store.usage_with_requests(&id).await.unwrap();
    for totals in [session.snapshot().usage, stored] {
        assert_eq!(totals.input, 200_000);
        assert_eq!((totals.cost_usd, totals.unpriced_requests), (None, 1));
    }
    assert_eq!(requests, 0);
    assert_eq!(session.accounting.report().requests_seen(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fresh_session_snapshot_already_carries_the_window() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    // The mock states 32k for every model.
    assert_eq!(session.snapshot().usage.context_window, Some(32_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_model_republishes_totals_under_the_new_window() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    {
        // As if the previous route had a different window.
        let mut usage = session.usage.write().unwrap();
        usage.context_window = Some(1_000);
        usage.context_tokens = 400;
        usage.input = 123;
    }
    let mut events = session.events.subscribe();

    session
        .set_model(ModelRoute::new("mock", "other-model"))
        .await
        .unwrap();

    let mut published = None;
    while let Ok((_, event)) = events.try_recv() {
        if let Event::UsageUpdated(usage) = event {
            published = Some(usage);
        }
    }
    let usage = published.expect("a model switch tells every client the new window");
    assert_eq!(usage.context_window, Some(32_000));
    assert_eq!(usage.context_tokens, 400, "the gauge reading is untouched");
    assert_eq!(usage.input, 123, "so are the totals");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unchanged_window_is_not_re_announced() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let mut events = session.events.subscribe();

    session.publish_context_window();

    while let Ok((_, event)) = events.try_recv() {
        assert!(!matches!(event, Event::UsageUpdated(_)), "{event:?}");
    }
}

/// A session opened before the reference catalog was in memory seeded the
/// fallback window; `Core::refresh_context_windows` (the daemon's warm-up and
/// every model-list round trip call it) fixes the gauge without a step.
#[tokio::test(flavor = "multi_thread")]
async fn refreshing_the_windows_corrects_a_gauge_seeded_too_early() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    session.usage.write().unwrap().context_window = Some(128_000);
    let mut events = session.events.subscribe();

    core.refresh_context_windows();

    let mut published = None;
    while let Ok((_, event)) = events.try_recv() {
        if let Event::UsageUpdated(usage) = event {
            published = Some(usage);
        }
    }
    assert_eq!(published.expect("announced").context_window, Some(32_000));
    assert_eq!(session.snapshot().usage.context_window, Some(32_000));
}

/// The gauge moved only with a turn's usage, so after `/compact` (or an automatic one) it kept
/// showing the pre-compaction size until the next turn ended.
#[tokio::test(flavor = "multi_thread")]
async fn compaction_republishes_the_gauge_at_the_compacted_size() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    {
        let mut history = main.history.lock().unwrap();
        for index in 0..10 {
            history.push(Message::user(format!("history {index}")));
        }
    }
    session.usage.write().unwrap().context_tokens = 30_000;
    mock.push(MockResponse::Text(
        crate::compaction::compaction_tests::SUMMARY.into(),
    ));
    let mut events = session.events.subscribe();

    assert!(crate::compaction::compact(&session, &main).await.unwrap());

    let mut published = None;
    while let Ok((_, event)) = events.try_recv() {
        if let Event::UsageUpdated(usage) = event {
            published = Some(usage);
        }
    }
    let usage = published.expect("a compaction tells every client the gauge moved");
    assert!(usage.context_tokens < 30_000, "{}", usage.context_tokens);
    assert_eq!(
        session.usage.read().unwrap().context_tokens,
        usage.context_tokens
    );
}
