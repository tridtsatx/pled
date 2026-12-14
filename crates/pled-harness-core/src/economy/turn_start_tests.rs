//! The first request of a route: a resumed session and a model switch are sized by what
//! is known of that route, not by nothing or by the previous route's last request.

use pled_harness_types::{Message, Usage};

use super::*;

fn priced() -> pled_harness_types::Pricing {
    pled_harness_types::Pricing {
        input_per_m: 1.0,
        output_per_m: 4.0,
        cache_read_per_m: Some(0.1),
        cache_write_per_m: Some(1.25),
        ..Default::default()
    }
}

/// `chars` characters of history in two-message turns, so a compaction has what to fold.
fn push_history(agent: &Agent, chars: usize) {
    let mut hist = agent.history.lock().unwrap();
    let turns = 20;
    for i in 0..turns {
        hist.push(Message::user("u".repeat(chars / (2 * turns - 1))));
        if i + 1 < turns {
            hist.push(Message::assistant_text("a".repeat(chars / (2 * turns - 1))));
        }
    }
}

fn answered(agent: &Agent, route: &ModelRoute, system_chars: usize, density: f64) {
    let req = CompletionRequest {
        system_static: "s".repeat(system_chars),
        ..Default::default()
    };
    crate::economy::note_request(agent, route, &req);
    crate::economy::note_usage(
        agent,
        &Usage {
            input_tokens: (f64::from(req.estimate_input_tokens()) * density) as u64,
            ..Default::default()
        },
    );
}

fn forced(plan: Option<Plan>) -> bool {
    plan.is_some_and(|plan| matches!(plan.decision.verdict, Verdict::Forced(_)))
}

/// A session reopened with a long history and a large system prompt: before its first
/// request nothing is measured, and the history alone is under the ceiling. The turn
/// start sizes the prompt the request will carry, so the ceiling decision is made there,
/// not after the provider refused the request.
#[tokio::test]
async fn a_resumed_session_meets_its_ceiling_on_the_first_request() {
    let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.pricing.insert("mock-model".into(), priced());
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let overhead = crate::turn::system::request_overhead(&session, &agent, &route)
        .await
        .expect("the mock route resolves");
    assert!(overhead > 0, "the system prompt and tools weigh something");
    let window = crate::compaction::context_window(&session, &route);
    let cap = crate::economy::ceiling(&session, &route)
        .tokens
        .min(window - crate::compaction::REPLY_RESERVE_TOKENS);
    // Under the ceiling by half the overhead: only the overhead takes it over.
    push_history(&agent, (cap - overhead / 2) as usize * 4);
    let history = agent.history.lock().unwrap().estimated_tokens;
    assert!(
        history < cap && history + overhead > cap,
        "{history} {overhead} {cap}"
    );

    let plan_now = || {
        plan(
            &session,
            &agent,
            &route,
            Moment::TurnStart { cold: true },
            &Stats::default(),
            false,
        )
    };
    assert!(
        !forced(plan_now()),
        "no overhead known yet: the ceiling reads the history alone"
    );

    let generation = agent.compaction_generation();
    at_turn_start(&session, &agent, &route).await;
    let state = agent.economy.lock(agent.compaction_generation());
    assert_eq!(
        state.prospect,
        Some((route.clone(), overhead)),
        "the turn start sized what the request will carry"
    );
    // The ceiling decision was taken there: a compaction ran, or found nothing to fold
    // and said so (a forced one, which the history alone would not have asked for).
    assert!(
        agent.compaction_generation() != generation || state.ceiling_stuck,
        "no ceiling decision at the first request"
    );
    drop(state);
    // And the same sizing is what every other reader sees until a request replaces it.
    let (context, raw, _) = crate::economy::prompt_now(&agent, &route, history);
    assert_eq!(raw, overhead);
    assert_eq!(context, history + overhead);
}

/// With the route's overhead known, the first request is checked against the ceiling
/// by plan: the verdict flips on the overhead alone.
#[tokio::test]
async fn the_prospect_overhead_is_what_takes_the_first_request_over_the_ceiling() {
    let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.pricing.insert("mock-model".into(), priced());
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let window = crate::compaction::context_window(&session, &route);
    let cap = crate::economy::ceiling(&session, &route)
        .tokens
        .min(window - crate::compaction::REPLY_RESERVE_TOKENS);
    push_history(&agent, (cap - 500) as usize * 4);
    let plan_now = || {
        plan(
            &session,
            &agent,
            &route,
            Moment::TurnStart { cold: true },
            &Stats::default(),
            false,
        )
    };
    assert!(!forced(plan_now()));
    agent.economy.lock(0).prospect = Some((route.clone(), 1_000));
    assert!(forced(plan_now()));
    // A prospect belongs to its route.
    agent.economy.lock(0).prospect = Some((ModelRoute::new("other", "m"), 1_000));
    assert!(!forced(plan_now()));
}

/// The agent's last request went to another model: its tokenizer, system prompt and
/// reply are not this route's. The route's own density (seen earlier in the session) is,
/// and with none known the default.
#[tokio::test]
async fn a_model_switch_is_sized_by_the_new_routes_density() {
    let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.pricing.insert("mock-model".into(), priced());
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let old = ModelRoute::new("old", "dense-model");
    push_history(&agent, 40_000);
    let history = agent.history.lock().unwrap().estimated_tokens;

    // The previous model counts twice what chars/4 says.
    answered(&agent, &old, 8_000, 2.0);
    let (_, _, density) = crate::economy::prompt_now(&agent, &route, history);
    assert_eq!(
        density.0,
        crate::economy::state::DEFAULT_DENSITY,
        "not the old model's 2.0"
    );
    let (_, _, density) = crate::economy::prompt_now(&agent, &old, history);
    assert_eq!(density.0, 2.0, "its own route is still measured");

    // The turn start estimates the new route's own system prompt and tools.
    at_turn_start(&session, &agent, &route).await;
    let overhead = crate::turn::system::request_overhead(&session, &agent, &route)
        .await
        .unwrap();
    let (context, raw, density) = crate::economy::prompt_now(&agent, &route, history);
    assert_eq!(
        (raw, density.0),
        (overhead, crate::economy::state::DEFAULT_DENSITY)
    );
    assert_eq!(context, density.prompt(overhead, history, 0));

    // The new route was seen before (cheap tokens: 0.5), then the session moved away.
    answered(&agent, &route, 4_000, 0.5);
    answered(&agent, &old, 8_000, 2.0);
    let (context, raw, density) = crate::economy::prompt_now(&agent, &route, history);
    assert_eq!(density.0, 0.5);
    assert_eq!(context, density.prompt(raw, history, 0));
    let inputs = plan(
        &session,
        &agent,
        &route,
        Moment::TurnStart { cold: true },
        &Stats::default(),
        false,
    )
    .and_then(|plan| plan.inputs)
    .expect("priced route");
    assert_eq!(
        inputs.context, context,
        "the turn-start decision reads the same C"
    );
    assert_eq!(
        inputs.growth,
        crate::economy::state::DEFAULT_GROWTH,
        "the old route's growth is dropped"
    );
    assert_eq!(inputs.output_per_request, 0, "and its reply");

    // The first request on the route takes over its remembered density.
    let req = CompletionRequest::default();
    crate::economy::note_request(&agent, &route, &req);
    assert_eq!(agent.economy.lock(0).density, Some(0.5));
}
