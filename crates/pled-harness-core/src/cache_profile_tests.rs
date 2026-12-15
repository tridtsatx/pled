use std::time::Instant;

use pled_harness_provider::cache_board::PERSIST_EVERY;
use pled_harness_types::cache_evidence::{CacheEvidence, CacheObservation};
use pled_harness_types::{CacheGranularity, CacheProfile, ModelRoute, Usage};

use crate::session::session_tests::setup_test_session_with;

#[tokio::test(flavor = "multi_thread")]
async fn a_route_without_a_prior_or_evidence_gets_the_default() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    assert_eq!(
        session.cache_profile(&ModelRoute::new("mock", "mock-model")),
        CacheProfile::default()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_documented_route_starts_from_its_prior_and_evidence_corrects_it() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let route = ModelRoute::new("anthropic", "claude-opus-5-5");
    let prior = session.cache_profile(&route);
    assert_eq!(prior.ttl_secs, Some(300));
    assert!(matches!(
        prior.granularity,
        CacheGranularity::Breakpoints { .. }
    ));

    // Seen alive after 10 minutes: the 5-minute prior was too short for this account.
    let mut evidence = CacheEvidence::default();
    evidence.fold(
        CacheObservation::Append {
            gap_secs: 600,
            expected_tokens: 30_000,
            read_tokens: 30_000,
        },
        prior.min_cacheable_tokens,
    );
    session
        .providers
        .cache_board()
        .seed(&route.provider, &route.model, evidence);
    assert_eq!(session.cache_profile(&route).ttl_secs, Some(600));
}

/// The economist and the idle planner read one lifetime, and it is the profile's: what
/// the provider documents, corrected by traffic. A prefix seen gone after 200 seconds is
/// not trusted for a documented 300; with no hit to bound it from below, the lifetime is
/// estimated a quarter under the miss rather than dropped (a dropped one reads as warm).
#[tokio::test(flavor = "multi_thread")]
async fn the_one_ttl_follows_the_provider_until_traffic_refutes_it() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    mock.set_prompt_cache_ttl(Some(std::time::Duration::from_secs(300)));
    let session = core.session(&id).unwrap();
    let route = ModelRoute::new("mock", "mock-model");
    assert_eq!(crate::economy::cache_ttl_secs(&session, &route), Some(300));

    let mut evidence = CacheEvidence::default();
    evidence.fold(
        CacheObservation::Append {
            gap_secs: 200,
            expected_tokens: 30_000,
            read_tokens: 0,
        },
        session.cache_prior(&route).min_cacheable_tokens,
    );
    session
        .providers
        .cache_board()
        .seed(&route.provider, &route.model, evidence);
    assert_eq!(crate::economy::cache_ttl_secs(&session, &route), Some(150));
}

#[tokio::test(flavor = "multi_thread")]
async fn responses_fold_into_the_board_and_reach_the_store_in_batches() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = ModelRoute::new("mock", "mock-model");
    let usage = |read| Usage {
        input_tokens: 20_000,
        cache_read_tokens: read,
        ..Usage::default()
    };
    // The first response only sets the baseline; each later one is an append sample.
    for i in 0..=PERSIST_EVERY {
        let read = if i % 2 == 0 { 0 } else { 20_000 };
        super::observe_response(
            &session,
            &agent,
            &route,
            &usage(read),
            tokio::time::Instant::now(),
        );
    }
    let seen = session
        .providers
        .cache_board()
        .get("mock", "mock-model")
        .unwrap();
    assert_eq!(seen.p_samples, PERSIST_EVERY);

    let started = Instant::now();
    loop {
        let rows = session.store.cache_evidences().await.unwrap();
        if let Some(row) = rows.first() {
            assert_eq!(row.evidence.p_samples, PERSIST_EVERY);
            break;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "the batch was never written"
        );
        tokio::task::yield_now().await;
    }
}
