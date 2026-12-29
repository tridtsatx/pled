//! Idle keep-warm / pre-expiry compaction on a paused clock with the mock provider.
//!
//! The store answers from its own thread, and a paused runtime that idles on it
//! auto-advances to the next timer. So waits on work spin on `yield_now` (the
//! runtime never idles, the clock stands still), and the clock is only moved by a
//! sleep that ends one second after the deadline under test: whatever the fired
//! work waits on, it cannot be overtaken by more than that second.

use std::sync::Arc;
use std::time::Duration;

use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_types::{Config, IdleCacheMode, Message, Pricing, TranscriptKind, Usage};

use super::*;
use crate::compaction::compaction_tests::SUMMARY;
use crate::session::session_tests::setup_test_session_with;

/// Deadlines below: a 5-minute TTL fires 30 s early, so at 270 s, 540 s, …
const FIRST: Duration = Duration::from_secs(270);

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn idle(mode: IdleCacheMode, ttl: &str, warm_for: &str) -> impl FnOnce(&mut Config) {
    let (ttl, warm_for) = (ttl.to_string(), warm_for.to_string());
    move |config: &mut Config| {
        config.context.idle.mode = mode;
        config.context.idle.ttl = ttl;
        config.context.idle.warm_for = warm_for;
        if matches!(mode, IdleCacheMode::Warm | IdleCacheMode::WarmThenCompact) {
            config.pricing.insert(
                "mock-model".into(),
                Pricing {
                    input_per_m: 2.0,
                    cache_read_per_m: Some(0.01),
                    output_per_m: 2.0,
                    ..Default::default()
                },
            );
        }
    }
}

fn usage(read: u64) -> Usage {
    Usage {
        input_tokens: 10_000,
        cache_read_tokens: read,
        output_tokens: 2,
        ..Default::default()
    }
}

fn warmable(main: &Agent, mock: &MockProvider, gaps: &[u64]) {
    let stats =
        crate::economy::stats::Stats::from_samples(pled_harness_store::economy::EconomySamples {
            think_ms: gaps.iter().map(|s| s * 1000).collect(),
            ..Default::default()
        });
    main.economy.stats.set(Arc::new(stats)).unwrap();
    mock.set_usage(usage(10_000));
}

/// Spin until `done` (bounded in real time); the paused clock does not move.
async fn settle(mut done: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "condition not met"
        );
        tokio::task::yield_now().await;
    }
}

/// Move the clock to `at` after the test's start.
async fn at(start: Instant, at: Duration) {
    tokio::time::sleep_until(start + at).await;
}

/// Submit `text` as the user without letting the clock move (an awaited submit
/// would idle on the store and jump to the armed deadline).
async fn submit(session: &Arc<Session>, text: &str) {
    let task = tokio::spawn({
        let session = session.clone();
        let text = text.to_string();
        async move { session.submit_user_message(text).await }
    });
    settle(|| task.is_finished()).await;
    task.await.unwrap().unwrap();
}

/// Send `text` as the user and wait until the turn and its post-block are done.
async fn turn(session: &Arc<Session>, main: &Arc<Agent>, text: &str) {
    submit(session, text).await;
    settle(|| !main.is_running()).await;
}

fn warm_pings(session: &Session) -> u32 {
    session.usage.read().unwrap().warm_pings
}

fn summarized(main: &Agent) -> bool {
    main.history.lock().unwrap().summary.is_some()
}

#[test]
fn margin_leaves_room_before_expiry() {
    assert_eq!(margin(secs(300)), secs(30));
    assert_eq!(margin(secs(1800)), secs(60));
    assert_eq!(margin(secs(60)), secs(15));
    assert_eq!(margin(secs(20)), secs(10));
    let now = Instant::now();
    assert_eq!(deadline(now, secs(300)), now + FIRST);
}

#[test]
fn step_follows_the_mode_and_warm_for() {
    let (early, late, warm_for) = (secs(60), secs(1800), secs(1800));
    assert_eq!(step(IdleCacheMode::Off, early, warm_for), Step::Stop);
    assert_eq!(step(IdleCacheMode::Warm, early, warm_for), Step::Warm);
    assert_eq!(step(IdleCacheMode::Warm, late, warm_for), Step::Stop);
    assert_eq!(step(IdleCacheMode::Compact, early, warm_for), Step::Compact);
    assert_eq!(
        step(IdleCacheMode::WarmThenCompact, early, warm_for),
        Step::Warm
    );
    assert_eq!(
        step(IdleCacheMode::WarmThenCompact, late, warm_for),
        Step::Compact
    );
}

#[tokio::test(start_paused = true)]
async fn off_arms_nothing_and_keeps_no_prefix() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(|config| config.context.economy.delegation = false).await;
    mock.set_prompt_cache_ttl(Some(secs(300)));
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;

    assert!(!main.idle.is_armed());
    assert!(main.idle.lock().seed.is_none(), "off copies nothing");
    tokio::time::sleep(secs(3600)).await;
    assert_eq!(mock.requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_delegation_wait_keeps_the_prefix_but_arms_nothing_without_subagents() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    mock.set_prompt_cache_ttl(Some(secs(300)));
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;

    assert!(main.idle.lock().seed.is_some(), "kept for a later wait");
    assert!(!main.idle.is_armed(), "no subagent: nothing to wait for");
    tokio::time::sleep(secs(3600)).await;
    assert_eq!(mock.requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn unknown_ttl_miss_then_another_turn_never_arms_warming() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "", "30m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[400]);
    let route = main.info().model;
    assert_eq!(session.cache_profile(&route).ttl_secs, None);
    mock.push(MockResponse::Text("one".into()));
    turn(&session, &main, "first").await;
    tokio::time::advance(secs(400)).await;
    mock.set_usage(usage(0));
    mock.push(MockResponse::Text("two".into()));
    turn(&session, &main, "miss").await;
    let evidence = session
        .providers
        .cache_board()
        .get(&route.provider, &route.model)
        .unwrap();
    assert_eq!(evidence.ttl_hi_secs, Some(400));
    mock.set_usage(usage(10_000));
    mock.push(MockResponse::Text("three".into()));
    turn(&session, &main, "next").await;
    assert_eq!(session.cache_profile(&route).ttl_secs, None);
    assert!(!main.idle.is_armed());
    tokio::time::advance(secs(1800)).await;
    assert_eq!(mock.requests().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_zero_read_ping_is_billed_once_and_does_not_refresh_the_cache() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "5m", "30m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[320]);
    let start = Instant::now();
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    mock.set_usage(usage(0));
    mock.push(MockResponse::Text("OK".into()));
    at(start, FIRST + secs(1)).await;
    settle(|| warm_pings(&session) == 1).await;
    at(start, secs(1801)).await;
    assert_eq!(mock.requests().len(), 2);
    assert!(!main.idle.is_armed());
    assert_eq!(session.usage.read().unwrap().input, 20_000);
    assert_eq!(
        main.cache_obs
            .gap_secs(&main.info().model, main.compaction_generation()),
        Some(1801)
    );
}

#[tokio::test(start_paused = true)]
async fn warming_requires_a_return_that_pays_for_the_whole_series() {
    for (gaps, read_price) in [
        (vec![], 0.01),
        (vec![120, 300, 2400], 0.01),
        // A single read costs less than a rewrite; six reads cost more.
        (vec![320], 0.4),
        (vec![320, 120, 120, 120], 0.1),
    ] {
        let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
            idle(IdleCacheMode::Warm, "5m", "30m")(cfg);
            cfg.pricing.get_mut("mock-model").unwrap().cache_read_per_m = Some(read_price);
        })
        .await;
        let session = core.session(&id).unwrap();
        let main = session.main_agent().unwrap();
        warmable(&main, &mock, &gaps);
        mock.push(MockResponse::Text("answer".into()));
        turn(&session, &main, "hi").await;
        assert!(!main.idle.is_armed(), "{gaps:?}, {read_price}");
        tokio::time::advance(secs(1800)).await;
        assert_eq!(mock.requests().len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_costly_hit_refreshes_the_clock_but_exhausts_the_warm_budget() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "5m", "12m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[620]);
    let start = Instant::now();
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    // The transport ignored the output limit; the first ping alone cost more than a miss.
    mock.set_usage(Usage {
        output_tokens: 11_000,
        ..usage(10_000)
    });
    mock.push(MockResponse::Text("OK".into()));
    at(start, FIRST + secs(1)).await;
    settle(|| warm_pings(&session) == 1 && !main.idle.is_armed()).await;
    assert_eq!(
        main.cache_obs
            .gap_secs(&main.info().model, main.compaction_generation()),
        Some(1)
    );
    at(start, secs(720)).await;
    assert_eq!(mock.requests().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn confirmed_ping_at_270_leaves_a_fifty_second_gap_at_turn_start() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "5m", "30m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[320]);
    let start = Instant::now();
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    mock.push(MockResponse::Text("OK".into()));
    at(start, FIRST + secs(1)).await;
    settle(|| warm_pings(&session) == 1).await;
    at(start, secs(320)).await;
    let generation = main.compaction_generation();
    {
        let state = main.economy.lock(generation);
        assert_eq!((state.requests, state.turn_requests), (1, 1));
    }
    let route = main.info().model;
    assert_eq!(main.cache_obs.gap_secs(&route, generation), Some(50));
    mock.push(MockResponse::Text("back".into()));
    turn(&session, &main, "back").await;
    let observed = session
        .providers
        .cache_board()
        .get(&route.provider, &route.model)
        .unwrap();
    assert_eq!(observed.p_samples, 1, "short-gap append, not a TTL probe");
    assert_eq!(observed.ttl_lo_secs, None);
}

#[tokio::test(start_paused = true)]
async fn ttl_comes_from_the_provider_unless_overridden_and_unknown_is_inert() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "", "30m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let start = Instant::now();

    warmable(&main, &mock, &[320]);
    // The mock documents no lifetime: inert.
    mock.push(MockResponse::Text("one".into()));
    turn(&session, &main, "hi").await;
    assert!(!main.idle.is_armed());

    // Now it does: armed, first ping at 5m − 30s.
    mock.set_prompt_cache_ttl(Some(secs(300)));
    mock.push(MockResponse::Text("two".into()));
    turn(&session, &main, "again").await;
    assert!(main.idle.is_armed());
    mock.push(MockResponse::Text("OK".into()));
    at(start, FIRST - secs(10)).await;
    assert_eq!(mock.requests().len(), 2);
    at(start, FIRST + secs(1)).await;
    settle(|| warm_pings(&session) == 1).await;
    assert_eq!(mock.requests().len(), 3);
    main.idle.disarm();

    // An override wins over the provider: `1m` pings at 45 s.
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "1m", "30m")).await;
    mock.set_prompt_cache_ttl(Some(secs(1800)));
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[320]);
    let start = Instant::now();
    mock.push(MockResponse::Text("one".into()));
    turn(&session, &main, "hi").await;
    mock.push(MockResponse::Text("OK".into()));
    at(start, secs(46)).await;
    settle(|| warm_pings(&session) == 1).await;
    assert_eq!(mock.requests().len(), 2);
    main.idle.disarm();
}

/// One lifetime for the solver and the idle planner: a route whose provider documents
/// none but whose traffic proved a prefix alive after 10 minutes is armed from it.
#[tokio::test(start_paused = true)]
async fn the_idle_ttl_is_the_one_the_economy_resolves() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "", "30m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[700]);
    let route = main.info().model;
    let evidence = pled_harness_types::cache_evidence::CacheEvidence {
        ttl_lo_secs: Some(600),
        ..Default::default()
    };
    session
        .providers
        .cache_board()
        .seed(&route.provider, &route.model, evidence);
    assert_eq!(crate::economy::cache_ttl_secs(&session, &route), Some(600));
    mock.push(MockResponse::Text("one".into()));
    turn(&session, &main, "hi").await;
    assert!(main.idle.is_armed(), "armed from the measured lifetime");
    main.idle.disarm();
}

#[tokio::test(start_paused = true)]
async fn warm_rearms_until_warm_for_and_never_touches_history() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "5m", "12m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[320, 620]);
    let start = Instant::now();
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    assert!(main.idle.is_armed());
    let rows = main.history.lock().unwrap().rows();
    for _ in 0..3 {
        mock.push(MockResponse::Text("OK".into()));
    }

    at(start, FIRST - secs(10)).await;
    assert_eq!(mock.requests().len(), 1, "nothing before 4m30s");
    at(start, FIRST + secs(1)).await;
    settle(|| warm_pings(&session) == 1).await;
    let requests = mock.requests();
    assert_eq!(requests.len(), 2, "first ping at 4m30s");
    let (real, ping) = (&requests[0], &requests[1]);
    assert_eq!(ping.system_static, real.system_static);
    assert_eq!(ping.system_dynamic, real.system_dynamic);
    assert_eq!(ping.tools, real.tools);
    assert_eq!(ping.effort, real.effort);
    assert_eq!(ping.max_output_tokens, Some(16));
    let history = main.history.lock().unwrap().for_model();
    assert_eq!(ping.messages.len(), history.len() + 1);
    assert_eq!(ping.messages[..history.len()], history[..], "the prefix");
    assert_eq!(
        ping.messages[history.len()].text(),
        pled_harness_provider::prompt_cache::WARM_PING_TEXT,
        "plus one ping"
    );
    assert_eq!(
        ping.cache_breakpoints,
        vec![history.len() - 1],
        "the history's own cache entry is read, so it is the one kept alive"
    );

    // Re-armed from the ping: 9m is inside `warm_for`, 13m30s is past it.
    at(start, FIRST * 2 + secs(1)).await;
    settle(|| warm_pings(&session) == 2).await;
    at(start, FIRST * 3 + secs(1)).await;
    settle(|| !main.idle.is_armed()).await;
    tokio::time::sleep(secs(1200)).await;
    assert_eq!(mock.requests().len(), 3);
    assert_eq!(warm_pings(&session), 2);
    assert_eq!(
        session.usage.read().unwrap().turns,
        1,
        "pings are not turns"
    );
    assert_eq!(main.history.lock().unwrap().rows(), rows);
    let persisted = session.store.usage_totals(&session.id).await.unwrap();
    assert_eq!((persisted.turns, persisted.warm_pings), (1, 2));
}

#[tokio::test(start_paused = true)]
async fn a_turn_cancels_the_armed_deadline_and_rearms_from_its_own_request() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "5m", "30m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[320]);
    let start = Instant::now();
    mock.push(MockResponse::Text("one".into()));
    turn(&session, &main, "hi").await;

    at(start, secs(120)).await;
    mock.push(MockResponse::Text("two".into()));
    turn(&session, &main, "again").await;
    mock.push(MockResponse::Text("OK".into()));

    // The first turn's 4m30s deadline is gone; the second's is at 6m30s.
    at(start, secs(380)).await;
    assert_eq!(mock.requests().len(), 2);
    assert_eq!(warm_pings(&session), 0);
    at(start, secs(120) + FIRST + secs(1)).await;
    settle(|| warm_pings(&session) == 1).await;
    assert_eq!(mock.requests().len(), 3);
    main.idle.disarm();
}

#[tokio::test(start_paused = true)]
async fn a_warm_reply_cut_before_its_usage_is_still_accounted() {
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Warm, "5m", "30m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[320]);
    let start = Instant::now();
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    let before = session.usage.read().unwrap().clone();
    // A transport that ignores the output cap: the reply is dropped at 512 chars,
    // before the usage event at its end.
    mock.push(MockResponse::Text("x".repeat(4000)));
    at(start, FIRST + secs(1)).await;
    settle(|| warm_pings(&session) == 1).await;
    let after = session.usage.read().unwrap().clone();
    let output = after.output - before.output;
    assert!(
        (100..=200).contains(&output),
        "~512 streamed chars estimated, not the mock's 20: {output}"
    );
    assert!(after.input > before.input, "the prompt is estimated too");
    main.idle.disarm();
}

/// Ten old requests, so a forced compaction has something to fold.
fn seed_history(main: &Agent) {
    let mut history = main.history.lock().unwrap();
    for index in 0..10 {
        history.push(Message::user(format!("old request {index}")));
    }
}

fn idle_notices(main: &Agent) -> usize {
    let transcript = main.transcript.lock().unwrap();
    transcript
        .tail
        .iter()
        .filter(|item| {
            matches!(&item.kind, TranscriptKind::Notice { text, .. }
                if text.starts_with("Compacted while idle"))
        })
        .count()
}

#[tokio::test(start_paused = true)]
async fn compact_is_gated_by_context_size() {
    // `compact_min_tokens = 0` is half the mock's 32k window: a small context stays.
    let (core, mock, _tmp, id) =
        setup_test_session_with(idle(IdleCacheMode::Compact, "5m", "30m")).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let start = Instant::now();
    seed_history(&main);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    assert!(main.idle.is_armed());
    at(start, FIRST + secs(1)).await;
    settle(|| !main.idle.is_armed() && !main.is_running()).await;
    tokio::time::sleep(secs(600)).await;
    assert_eq!(mock.requests().len(), 1, "no summary call");
    assert!(!summarized(&main));

    // Above the floor it compacts once, while the cache is hot, with its own notice.
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        idle(IdleCacheMode::Compact, "5m", "30m")(config);
        config.context.idle.compact_min_tokens = 1;
    })
    .await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let start = Instant::now();
    seed_history(&main);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    mock.push(MockResponse::Text(SUMMARY.into()));
    at(start, FIRST - secs(10)).await;
    assert!(!summarized(&main));
    at(start, FIRST + secs(1)).await;
    settle(|| summarized(&main) && !main.is_running() && !main.idle.is_armed()).await;
    assert_eq!(mock.requests().len(), 2, "one summary call");
    assert_eq!(idle_notices(&main), 1);
    assert_eq!(warm_pings(&session), 0);
}

/// The floor (and the hot-or-cold price of the summary) read the context in the
/// provider's tokens, as every other decision does, not the raw `chars/4` estimate:
/// a prompt the provider counts at twice its estimate is over a floor set just above
/// the estimate.
#[tokio::test(start_paused = true)]
async fn the_idle_floor_reads_the_context_in_provider_tokens() {
    // What the seeded session's request weighs by the estimate (system prompt, tools,
    // history), measured on a throwaway session of the same shape.
    let estimate = {
        let (core, mock, _tmp, id) =
            setup_test_session_with(idle(IdleCacheMode::Off, "5m", "30m")).await;
        let session = core.session(&id).unwrap();
        let main = session.main_agent().unwrap();
        seed_history(&main);
        mock.push(MockResponse::Text("answer".into()));
        turn(&session, &main, "hi").await;
        mock.requests()[0].estimate_input_tokens()
    };
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        idle(IdleCacheMode::Compact, "5m", "30m")(config);
        config.context.idle.compact_min_tokens = estimate + 100;
    })
    .await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let start = Instant::now();
    seed_history(&main);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    // The provider counted that same request at twice the estimate.
    crate::economy::note_usage(
        &main,
        &Usage {
            input_tokens: u64::from(estimate) * 2,
            ..Default::default()
        },
    );
    mock.push(MockResponse::Text(SUMMARY.into()));
    at(start, FIRST + secs(1)).await;
    settle(|| summarized(&main) && !main.is_running() && !main.idle.is_armed()).await;
    assert_eq!(mock.requests().len(), 2, "one summary call");
}

/// What one idle compaction of a seeded history sent and cost.
struct IdleSummary {
    /// The turn's request first, then every summary request.
    requests: Vec<pled_harness_provider::CompletionRequest>,
    summary: String,
    turn_usage: pled_harness_types::UsageTotals,
    after: pled_harness_types::UsageTotals,
}

/// Idle compaction (`compact`, floor 1) with the summary on `compaction_model`,
/// the mock answering the summary calls with `answers` in order.
async fn idle_summary(compaction_model: Option<&str>, answers: &[&str]) -> IdleSummary {
    let compaction_model = compaction_model.map(str::to_string);
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        idle(IdleCacheMode::Compact, "5m", "30m")(config);
        config.context.idle.compact_min_tokens = 1;
        config.context.compaction_model = compaction_model;
    })
    .await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let start = Instant::now();
    seed_history(&main);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    let turn_usage = session.usage.read().unwrap().clone();
    for answer in answers {
        mock.push(MockResponse::Text((*answer).into()));
    }
    at(start, FIRST + secs(1)).await;
    settle(|| summarized(&main) && !main.is_running() && !main.idle.is_armed()).await;
    let summary = main.history.lock().unwrap().summary.clone().unwrap();
    let after = session.usage.read().unwrap().clone();
    IdleSummary {
        requests: mock.requests(),
        summary,
        turn_usage,
        after,
    }
}

#[tokio::test(start_paused = true)]
async fn the_idle_summary_is_asked_of_the_whole_cached_prompt() {
    let run = idle_summary(None, &[SUMMARY]).await;
    assert_eq!(run.requests.len(), 2);
    let (turn, summary) = (&run.requests[0], &run.requests[1]);
    assert_eq!(summary.model, turn.model);
    assert_eq!(summary.system_static, turn.system_static);
    assert_eq!(summary.system_dynamic, turn.system_dynamic);
    assert_eq!(summary.tools, turn.tools);
    assert_eq!(summary.effort, turn.effort);
    assert!(turn.cache_key.is_some());
    assert_eq!(summary.cache_key, turn.cache_key);
    let cached = turn.messages.len();
    assert_eq!(
        summary.messages[..cached],
        turn.messages[..],
        "the turn's prefix, byte for byte"
    );
    // Then the reply that ended the turn and one instruction for ALL of it.
    assert_eq!(summary.messages.len(), cached + 2);
    assert_eq!(summary.messages[cached].text(), "answer");
    let instruction = summary.messages[cached + 1].text();
    assert!(
        instruction.contains("Summarize the WHOLE conversation above"),
        "{instruction}"
    );
    assert!(
        !instruction.contains("1.."),
        "no boundary to misread: {instruction}"
    );
    assert!(
        instruction.contains("do not call any tool"),
        "{instruction}"
    );
    assert!(instruction.contains("## Goal & user constraints"));
    assert!(summary.max_output_tokens.is_some(), "the answer is bounded");
    assert!(run.summary.starts_with(SUMMARY), "{}", run.summary);

    // The summary call is paid for: in the totals, not as a turn.
    assert_eq!(run.after.turns, run.turn_usage.turns);
    assert_eq!(
        run.after.input,
        run.turn_usage.input + 100,
        "the mock's usage"
    );
    assert_eq!(run.after.output, run.turn_usage.output + 20);
    assert_eq!(run.after.warm_pings, 0);
}

#[tokio::test(start_paused = true)]
async fn a_hot_answer_that_is_no_summary_falls_back_to_the_transcript() {
    let run = idle_summary(None, &["OK", SUMMARY]).await;
    assert_eq!(run.requests.len(), 3, "in place, then the transcript");
    let fallback = &run.requests[2];
    assert_eq!(fallback.cache_key, run.requests[0].cache_key);
    assert!(fallback.tools.is_empty());
    assert_eq!(fallback.messages.len(), 1);
    assert!(fallback.messages[0].text().contains("<conversation>"));
    assert!(run.summary.starts_with(SUMMARY), "{}", run.summary);
    assert_eq!(
        run.after.input,
        run.turn_usage.input + 200,
        "both calls are paid for"
    );
}

#[tokio::test(start_paused = true)]
async fn an_idle_summary_on_another_model_keeps_the_transcript_path() {
    let run = idle_summary(Some("mock/summary-model"), &[SUMMARY]).await;
    assert_eq!(run.requests.len(), 2);
    let (turn, summary) = (&run.requests[0], &run.requests[1]);
    assert_eq!(summary.model, "summary-model");
    assert!(summary.tools.is_empty());
    assert_ne!(summary.system_static, turn.system_static);
    assert_eq!(summary.messages.len(), 1, "one rendered transcript");
    assert!(summary.messages[0].text().contains("<conversation>"));
    assert_eq!(run.after.input, run.turn_usage.input + 100);
}

#[tokio::test(start_paused = true)]
async fn warm_then_compact_compacts_at_the_deadline_after_warm_for() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        idle(IdleCacheMode::WarmThenCompact, "5m", "5m")(config);
        config.context.idle.compact_min_tokens = 1;
    })
    .await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    warmable(&main, &mock, &[320]);
    let start = Instant::now();
    seed_history(&main);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    mock.push(MockResponse::Text("OK".into()));
    mock.push(MockResponse::Text(SUMMARY.into()));

    // 4m30s is inside `warm_for`: warm. 9m is past it: compact instead.
    at(start, FIRST + secs(1)).await;
    settle(|| warm_pings(&session) == 1).await;
    assert!(!summarized(&main));
    at(start, FIRST * 2 + secs(1)).await;
    settle(|| summarized(&main) && !main.is_running() && !main.idle.is_armed()).await;
    assert_eq!(mock.requests().len(), 3);
    assert_eq!(idle_notices(&main), 1);
}

#[tokio::test(start_paused = true)]
async fn a_message_sent_during_idle_compaction_is_queued_then_run() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        idle(IdleCacheMode::Compact, "5m", "30m")(config);
        config.context.idle.compact_min_tokens = 1;
    })
    .await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let start = Instant::now();
    seed_history(&main);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    // The summary call is slow: the user writes while it runs.
    mock.push(MockResponse::Slow {
        text: SUMMARY.into(),
        delay: secs(5),
    });
    mock.push(MockResponse::Text("reply to the late message".into()));
    at(start, FIRST + secs(1)).await;
    settle(|| mock.requests().len() == 2).await;
    assert!(main.is_running(), "compaction holds the turn lock");
    submit(&session, "late message").await;
    assert!(
        main.injections.has_user_admission(),
        "the message queues behind the compaction"
    );

    at(start, FIRST + secs(10)).await;
    settle(|| mock.requests().len() == 3 && !main.is_running()).await;
    let requests = mock.requests();
    let last = requests.last().unwrap();
    assert!(
        last.messages
            .iter()
            .any(|message| message.text().contains("late message")),
        "the queued message reached the model"
    );
    assert!(summarized(&main));
    assert!(
        !last
            .messages
            .iter()
            .any(|message| message.text().contains("old request 0")),
        "the turn ran on the compacted history"
    );
}

/// The control trace: one turn and two summary attempts (a hot answer that is no
/// summary, then the transcript fallback), every request reporting 1000 in (400 read)
/// and 42 out of which 18 are reasoning. The adapter's usage, the live totals (the
/// report), the store's ledger and the price agree: three requests, output billed
/// once, every summary attempt paid for. Then an unpriced route: its requests are
/// counted as unpriced, never as free.
#[tokio::test(start_paused = true)]
async fn adapter_ledger_and_report_agree_on_a_turn_and_two_summary_attempts() {
    let pricing = pled_harness_types::Pricing {
        input_per_m: 3.0,
        output_per_m: 15.0,
        cache_read_per_m: Some(0.3),
        cache_write_per_m: Some(3.75),
        ..Default::default()
    };
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        idle(IdleCacheMode::Compact, "5m", "30m")(config);
        config.context.idle.compact_min_tokens = 1;
        config.pricing.insert("mock-model".to_string(), pricing);
    })
    .await;
    let request = pled_harness_types::Usage {
        input_tokens: 1_000,
        output_tokens: 42,
        reasoning_tokens: 18,
        cache_read_tokens: 400,
        cache_write_tokens: 0,
    };
    mock.set_usage(request);
    let session = core.session(&id).unwrap();
    let mut events = session.events.subscribe();
    let main = session.main_agent().unwrap();
    let start = Instant::now();
    seed_history(&main);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    mock.push(MockResponse::Text("OK".into()));
    mock.push(MockResponse::Text(SUMMARY.into()));
    at(start, FIRST + secs(1)).await;
    settle(|| summarized(&main) && !main.is_running() && !main.idle.is_armed()).await;

    let requests = mock.requests().len() as u64;
    assert_eq!(requests, 3, "the turn, the hot attempt, the fallback");
    // One request's price: 600 uncached at 3, 400 read at 0.3, 42 out at 15.
    let one = (600.0 * 3.0 + 400.0 * 0.3 + 42.0 * 15.0) / 1e6;
    assert!(
        (pricing.cost_usd(&request) - one).abs() < 1e-12,
        "reasoning billed once"
    );
    let report = session.usage.read().unwrap().clone();
    let ledger = session.store.usage_totals(&session.id).await.unwrap();
    let mut published = None;
    while let Ok((_, event)) = events.try_recv() {
        if let pled_harness_types::Event::UsageUpdated(usage) = event {
            published = Some(usage);
        }
    }
    let ui = published.unwrap();
    for (name, totals) in [("report", &report), ("ledger", &ledger), ("UI", &ui)] {
        assert_eq!(totals.input, 1_000 * requests, "{name}");
        assert_eq!(totals.output, 42 * requests, "{name}");
        assert_eq!(totals.reasoning, 18 * requests, "{name}");
        assert_eq!(totals.cache_read, 400 * requests, "{name}");
        let cost = totals.cost_usd.expect("priced");
        assert!(
            (cost - one * requests as f64).abs() < 1e-9,
            "{name}: {cost}"
        );
        assert_eq!(totals.unpriced_requests, 0, "{name}");
        assert_eq!(totals.turns, 1, "{name}: summaries are not turns");
    }

    // No tariff for the route: the request is unpriced, and the total stays a sum of
    // the priced ones instead of growing by a zero.
    let unpriced = pled_harness_types::ModelRoute::new("mock", "no-price-model");
    let observation = crate::measurements::Observation::reported(std::time::Duration::ZERO);
    let call = session.measure_call(&unpriced, request, "summary", true, observation);
    assert_eq!((call.cost_usd, call.price_source), (None, "unknown"));
    session
        .record_side_request(
            &main,
            &unpriced,
            request,
            crate::session_usage::SideRequest::Summary,
            observation,
        )
        .await;
    let report = session.usage.read().unwrap().clone();
    assert_eq!(report.unpriced_requests, 1);
    assert!((report.cost_usd.unwrap() - one * requests as f64).abs() < 1e-9);
    let ledger = session.store.usage_totals(&session.id).await.unwrap();
    assert_eq!(ledger.unpriced_requests, 1);
}

/// The freehand profile has no idle moment: whatever the idle mode says, nothing is
/// copied, no timer is armed and no paid keep-warm ping goes out.
#[tokio::test(start_paused = true)]
async fn freehand_never_arms_a_timer_or_pings() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        idle(IdleCacheMode::WarmThenCompact, "5m", "12m")(config);
        for tier in pled_harness_types::ModelTier::ALL {
            config.profiles.tier_mut(tier).prompt =
                Some(pled_harness_types::PromptVariant::Freehand);
        }
    })
    .await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    assert!(crate::economy::is_freehand(&session, &main));
    warmable(&main, &mock, &[320, 620]);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;

    assert!(
        main.idle.lock().seed.is_none(),
        "nothing is kept to ping with"
    );
    assert!(!main.idle.is_armed());
    tokio::time::sleep(secs(3600)).await;
    assert_eq!(mock.requests().len(), 1, "only the real request");
    assert_eq!(warm_pings(&session), 0);
}

#[tokio::test(start_paused = true)]
async fn interrupt_cancels_in_flight_idle_compaction() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        idle(IdleCacheMode::Compact, "5m", "30m")(config);
        config.context.idle.compact_min_tokens = 1;
    })
    .await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let start = Instant::now();
    seed_history(&main);
    mock.push(MockResponse::Text("answer".into()));
    turn(&session, &main, "hi").await;
    mock.push(MockResponse::Slow {
        text: SUMMARY.into(),
        delay: secs(30),
    });
    at(start, FIRST + secs(1)).await;
    settle(|| mock.requests().len() == 2).await;
    assert!(main.is_running(), "idle compaction holds the turn lock");

    session.interrupt();
    settle(|| !main.is_running()).await;
    assert!(
        !summarized(&main),
        "interrupted idle compaction must not commit"
    );
}
