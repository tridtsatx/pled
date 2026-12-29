use std::sync::Arc;

use pled_harness_types::{CallId, ContentBlock, Message, PruningMode, Role};

use super::super::cuts;

use super::*;

fn call(id: &str, name: &str, input: serde_json::Value) -> Message {
    Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolUse {
            id: CallId::new(id),
            name: name.to_string(),
            input,
        }],
    )
}

fn rows(messages: Vec<Message>) -> Vec<(u64, Arc<Message>)> {
    messages
        .into_iter()
        .enumerate()
        .map(|(i, m)| (i as u64, Arc::new(m)))
        .collect()
}

/// A read of `a.rs` edited afterwards (a rules mark), then a grep the model marked,
/// then two user turns.
fn history() -> Vec<(u64, Arc<Message>)> {
    rows(vec![
        Message::user("go"),
        call("r1", "read", serde_json::json!({"path": "a.rs"})),
        Message::tool_result(CallId::new("r1"), "fn a() {}", false),
        call("e1", "edit", serde_json::json!({"path": "a.rs"})),
        Message::tool_result(CallId::new("e1"), "ok", false),
        call("g1", "grep", serde_json::json!({"pattern": "x"})),
        Message::tool_result(CallId::new("g1"), "many hits", false),
        Message::user("next"),
        Message::user("again"),
    ])
}

fn sorted(set: HashSet<CallId>) -> Vec<String> {
    let mut v: Vec<String> = set.into_iter().map(|c| c.as_str().to_string()).collect();
    v.sort();
    v
}

#[test]
fn pruning_modes_pick_their_sources() {
    let rows = history();
    let marks = [CallId::new("g1")];
    // The model's marks plus the rules' (a model that marks nothing is still pruned).
    assert_eq!(
        sorted(cuts::targets(PruningMode::ModelMarks, &rows, &marks)),
        ["g1", "r1"]
    );
    assert_eq!(
        sorted(cuts::targets(PruningMode::ModelMarks, &rows, &[])),
        ["r1"]
    );
    assert_eq!(
        sorted(cuts::targets(PruningMode::RulesWithHints, &rows, &marks)),
        ["g1", "r1"]
    );
    assert_eq!(
        sorted(cuts::targets(PruningMode::Rules, &rows, &marks)),
        ["r1"]
    );
    // Aggressive: every result before the last turn too.
    assert_eq!(
        sorted(cuts::targets(
            PruningMode::AggressiveRules { keep_turns: 1 },
            &rows,
            &[]
        )),
        ["e1", "g1", "r1"]
    );
}

#[test]
fn wire_indices_follow_identity_through_the_summary_offset() {
    let mut hist = History::default();
    for text in ["a", "b", "c"] {
        hist.push(Message::user(text));
    }
    hist.summary = Some("earlier".to_string());
    let wire = hist.for_model();
    assert_eq!(wire.len(), 4);
    assert_eq!(wire_indices(&hist, &wire, &[2, 0, 99]), vec![3, 1]);
}

fn priced(input: f64, cache_read: f64, cache_write: f64) -> pled_harness_types::Pricing {
    pled_harness_types::Pricing {
        input_per_m: input,
        output_per_m: input * 4.0,
        cache_read_per_m: Some(cache_read),
        cache_write_per_m: Some(cache_write),
        ..Default::default()
    }
}

fn stepped() -> pled_harness_types::Pricing {
    use pled_harness_types::{PriceStep, PriceSteps, Pricing};
    Pricing {
        input_per_m: 2.0,
        output_per_m: 10.0,
        cache_read_per_m: Some(0.1),
        cache_write_per_m: Some(2.5),
        steps: PriceSteps::from_steps([PriceStep {
            above_input_tokens: 272_000,
            input_per_m: 4.0,
            output_per_m: 15.0,
            cache_read_per_m: Some(0.2),
            cache_write_per_m: Some(5.0),
        }]),
    }
}

#[tokio::test]
async fn first_request_prices_only_the_sent_prefix_and_crosses_above_272k() {
    let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.pricing.insert("wide".into(), stepped());
        cfg.context.default_context_window = 1_000_000;
        cfg.context.keep_recent_messages = 64;
        cfg.context.economy.time_weight = 0.0;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = ModelRoute::new("wide-provider", "wide");
    // Make the real stub save exactly 3,500 tokens, independent of the header length.
    let stub = compaction::shrinking_stub("grep", None, &"x".repeat(14_000), false).unwrap();
    let result = 3_500 + pled_harness_types::estimate_tokens(&stub);
    let sent = {
        let mut hist = agent.history.lock().unwrap();
        let grep = call("old", "grep", serde_json::json!({}));
        let prefix = 262_500 - grep.estimate_tokens();
        hist.push(Message::user("p".repeat(prefix as usize * 4)));
        hist.push(grep);
        hist.push(Message::tool_result(
            CallId::new("old"),
            "x".repeat(result as usize * 4),
            false,
        ));
        hist.push(Message::user("q".repeat((6_500 - result) as usize * 4)));
        CompletionRequest {
            model: route.model.clone(),
            messages: hist.for_request(),
            ..Default::default()
        }
    };
    assert_eq!(sent.estimate_input_tokens(), 269_000);
    super::super::note_request(&agent, &route, &sent);
    super::super::note_usage(
        &agent,
        &pled_harness_types::Usage {
            input_tokens: 269_000,
            output_tokens: 1_000,
            ..Default::default()
        },
    );
    {
        let mut state = agent.economy.lock(0);
        state.mark([CallId::new("old")]);
        state.remaining = Some((1, state.requests));
    }
    let reply = call("new", "read", serde_json::json!({}));
    let tail = 2_000 - reply.estimate_tokens();
    {
        let mut hist = agent.history.lock().unwrap();
        hist.push(reply);
        hist.push(Message::tool_result(
            CallId::new("new"),
            "y".repeat(tail as usize * 4),
            false,
        ));
    }
    let evaluate = || {
        plan(
            &session,
            &agent,
            &route,
            Moment::Step,
            &Stats::default(),
            true,
        )
        .unwrap()
    };
    for (extra, context, keep, cut, verdict) in [
        (0, 271_000, 0.04190, 0.04875, Verdict::Keep),
        (1_000, 272_000, 0.04440, 0.05125, Verdict::Keep),
        (1, 272_001, 0.083805, 0.0512525, Verdict::Cut),
    ] {
        if extra != 0 {
            agent
                .history
                .lock()
                .unwrap()
                .push(Message::user("z".repeat(extra * 4)));
        }
        let p = evaluate();
        let i = p.inputs.unwrap();
        assert_eq!((p.context, i.horizon, i.growth), (context, 1, 2_000));
        let c = p.batch.unwrap().cut;
        assert_eq!((c.removed, c.rewrite), (3_500, context - 266_000));
        let d = p.decision;
        assert_eq!(d.compact, None);
        assert!((d.keep - keep).abs() < 1e-10, "{context}: {d:?}");
        assert!((d.cut.unwrap() - cut).abs() < 1e-10, "{context}: {d:?}");
        assert_eq!(d.verdict, verdict);
    }
    // A cut of a fresh result cannot read the unsent assistant call before it.
    {
        let mut state = agent.economy.lock(0);
        state.marks.clear();
        state.mark([CallId::new("new")]);
    }
    let fresh = evaluate().batch.unwrap().cut;
    assert_eq!(fresh.rewrite + fresh.removed, 3_001);
    // A previous cut has already broken the prefix even before the next send.
    crate::context_breakdown::stub_results(&session, &agent, &HashSet::from([CallId::new("old")]))
        .await;
    let p = evaluate();
    assert!(
        (p.decision.keep - 0.0512525).abs() < 1e-10,
        "{:?}",
        p.decision
    );
}

#[tokio::test]
async fn without_usage_the_sent_overhead_counts_and_a_cut_limits_the_hot_summary_too() {
    let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.pricing.insert("mock-model".into(), stepped());
        cfg.context.compaction_model = Some("mock/mock-model".into());
        cfg.context.keep_recent_messages = 2;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let sent = {
        let mut hist = agent.history.lock().unwrap();
        // ~500 tokens ahead of the cut: a span a summary can beat.
        hist.push(Message::user(format!("fold this{}", "!".repeat(2_000))));
        hist.push(call("g", "grep", serde_json::json!({})));
        hist.push(Message::tool_result(
            CallId::new("g"),
            "x".repeat(12_000),
            false,
        ));
        hist.push(Message::assistant_text("done"));
        CompletionRequest {
            system_static: "s".repeat(16_000),
            messages: hist.for_request(),
            ..Default::default()
        }
    };
    super::super::note_request(&agent, &route, &sent);
    {
        let mut hist = agent.history.lock().unwrap();
        hist.push(Message::user("y".repeat(4_000)));
        hist.push(Message::assistant_text("z".repeat(4_000)));
    }
    let inputs = || {
        plan(
            &session,
            &agent,
            &route,
            Moment::Step,
            &Stats::default(),
            false,
        )
        .unwrap()
        .inputs
        .unwrap()
    };
    let before = inputs();
    assert_eq!(before.overhead, 4_000);
    assert_eq!(before.context, sent.estimate_input_tokens() + 2_000);
    assert_eq!(before.reusable, sent.estimate_input_tokens());
    crate::context_breakdown::stub_results(&session, &agent, &HashSet::from([CallId::new("g")]))
        .await;
    let after = inputs();
    let kept = 4_000 + sent.messages[0].estimate_tokens() + sent.messages[1].estimate_tokens();
    assert_eq!(after.reusable, kept);
    assert_eq!(after.summary.unwrap().reusable, kept);
}

#[tokio::test]
async fn each_suffix_is_evaluated_once_and_first_minimum_wins_across_tiers() {
    use cost::cost_tests::STEPS;
    let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.pricing.insert("wide".into(), stepped());
        cfg.pricing.insert("free".into(), Default::default());
        cfg.context.default_context_window = 1_000_000;
        cfg.context.keep_recent_messages = 256;
        cfg.context.economy.time_weight = 0.0;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let messages = {
        let mut hist = agent.history.lock().unwrap();
        hist.push(Message::user("p".repeat(4 * 180_000)));
        for i in 0..100 {
            let id = i.to_string();
            hist.push(call(&id, "grep", serde_json::json!({})));
            hist.push(Message::tool_result(
                CallId::new(id),
                "x".repeat(4_000),
                false,
            ));
        }
        hist.for_request()
    };
    for (model, n, first, verdict) in [
        // At 280,200 tokens ten stubs just cross back to the cheaper tier.
        ("wide", 1, 182, Verdict::Cut),
        ("wide", 2_000, 2, Verdict::Cut),
        ("free", 1, 200, Verdict::Keep),
    ] {
        let route = ModelRoute::new("wide-provider", model);
        let sent = CompletionRequest {
            model: model.into(),
            messages: messages.clone(),
            ..Default::default()
        };
        super::super::note_request(&agent, &route, &sent);
        {
            let mut state = agent.economy.lock(0);
            state.mark((0..100).map(|i| CallId::new(i.to_string())));
            state.remaining = Some((n, state.requests));
        }
        STEPS.set(0);
        let p = plan(
            &session,
            &agent,
            &route,
            Moment::Step,
            &Stats::default(),
            true,
        )
        .unwrap();
        assert_eq!(STEPS.get(), 101 * n, "100 suffixes plus keep");
        assert_eq!(p.decision.verdict, verdict, "{:?}", p.decision);
        assert_eq!(p.batch.unwrap().first, first);
    }
}

fn is_stub(agent: &Agent, call: &str) -> bool {
    agent.history.lock().unwrap().messages.iter().any(|m| {
        m.content.iter().any(|b| {
            matches!(b, ContentBlock::ToolResult { call_id, content, .. }
                if call_id.as_str() == call && content.starts_with(crate::compaction::STUB_PREFIX))
        })
    })
}

/// Multi-turn (the opencode lean-context case): a user turn's results become cuttable
/// once later turns push them out of the kept ones, and the boundary is decided before
/// the new turn's first request even while the cache is warm — cut where it pays over
/// the work ahead, kept where cache reads are so cheap that rewriting the turn after them
/// costs more. The bench's tasks are single-turn; this is the regression for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_warm_user_turn_boundary_cuts_old_results_only_where_it_pays() {
    // Sonnet-like: a cache write costs 12.5× a read. DeepSeek-like: no write premium, but
    // a read is 50× cheaper than input, so the rewrite outweighs what the cut saves.
    for (pricing, cut) in [
        (priced(3.0, 0.30, 3.75), true),
        (priced(0.165, 0.0033, 0.165), false),
    ] {
        let (core, _mock, _tmp, id) =
            crate::session::session_tests::setup_test_session_with(|cfg| {
                cfg.pricing.insert("mock-model".to_string(), pricing);
                // Whatever tier the mock model rates: the plugin's rule, results of the
                // last two user turns kept.
                let p = &mut cfg.profiles;
                for tier in [&mut p.frontier, &mut p.standard, &mut p.flash, &mut p.nano] {
                    tier.pruning = Some(pled_harness_types::config::PruningKind::AggressiveRules);
                    tier.keep_turns = Some(2);
                }
                cfg.context.economy.time_weight = 0.0;
                // Every message is kept tail: a summary cannot shrink this history, the
                // question is cut or keep.
                cfg.context.keep_recent_messages = 64;
            })
            .await;
        let session = core.session(&id).unwrap();
        let agent = session.main_agent().unwrap();
        let route = agent.info().model;
        {
            let mut hist = agent.history.lock().unwrap();
            hist.push(Message::user("turn 1"));
            hist.push(call("g1", "grep", serde_json::json!({"pattern": "a"})));
            // ~2.5K tokens read in turn 1, ~4.5K in turn 2: the cut frees R ≈ 2.3K and
            // rewrites T ≈ 4.7K. Over N = 20 requests it pays when T/R < (N−1)·q/(w−r):
            // 2.6 Sonnet-like, 1.3 DeepSeek-like (q: a later request's expected price per
            // kept token, 5% of them cold).
            hist.push(Message::tool_result(
                CallId::new("g1"),
                "hit\n".repeat(2_500),
                false,
            ));
            hist.push(Message::assistant_text("found it"));
            hist.push(Message::user("turn 2"));
            hist.push(call("g2", "grep", serde_json::json!({"pattern": "b"})));
            hist.push(Message::tool_result(
                CallId::new("g2"),
                "row\n".repeat(4_500),
                false,
            ));
            hist.push(Message::assistant_text("done"));
            hist.push(Message::user("turn 3"));
        }
        // The previous request went out just now: the cache is warm. No growth per
        // request: the mock's 32K window would otherwise force compactions into both
        // branches and the question is the cut alone.
        let messages = agent.history.lock().unwrap().for_model();
        let sent = pled_harness_provider::CompletionRequest {
            model: route.model.clone(),
            messages,
            ..Default::default()
        };
        crate::economy::note_request(&agent, &route, &sent);
        crate::cache_profile::observe_response(
            &session,
            &agent,
            &route,
            &pled_harness_types::Usage {
                input_tokens: u64::from(sent.estimate_input_tokens()),
                ..Default::default()
            },
            tokio::time::Instant::now(),
        );
        agent.economy.lock(agent.compaction_generation()).growth = 0;
        let seen = plan(
            &session,
            &agent,
            &route,
            Moment::TurnStart { cold: false },
            &Stats::default(),
            false,
        )
        .map(|p| (p.decision, p.batch.map(|b| (b.calls, b.cut)), p.inputs));
        at_turn_start(
            &session,
            &agent,
            &route,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await;
        assert_eq!(is_stub(&agent, "g1"), cut, "{pricing:?}: {seen:?}");
        // Turn 2 is one of the two kept turns.
        assert!(!is_stub(&agent, "g2"), "{seen:?}");
    }
}

/// The context after a step is the last request's prompt plus the step's reply and
/// results, in the provider's tokens: a large result is seen at once (not one request
/// late), and the system-plus-tools part is its own measured size, not "reported minus
/// estimate" that soaks up the `chars/4` error.
#[tokio::test(flavor = "multi_thread")]
async fn the_ceiling_sees_the_steps_results_in_provider_tokens() {
    let (core, _mock, _tmp, id) =
        crate::session::session_tests::setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    agent.history.lock().unwrap().push(Message::user("go"));
    let messages = agent.history.lock().unwrap().for_model();
    let sent = pled_harness_provider::CompletionRequest {
        model: route.model.clone(),
        system_static: "s".repeat(4_000),
        messages,
        ..Default::default()
    };
    crate::economy::note_request(&agent, &route, &sent);
    // Dense text: the provider counts twice what `chars/4` says.
    let usage = pled_harness_types::Usage {
        input_tokens: u64::from(sent.estimate_input_tokens() * 2),
        ..Default::default()
    };
    agent.note_request_usage(&usage);
    crate::economy::note_usage(&agent, &usage);
    {
        let mut hist = agent.history.lock().unwrap();
        hist.push(call("r1", "read", serde_json::json!({"path": "big"})));
        // 25K estimated tokens, 50K counted: past the mock's 32K window.
        hist.push(Message::tool_result(
            CallId::new("r1"),
            "x".repeat(100_000),
            false,
        ));
    }
    let wire: u32 = agent
        .history
        .lock()
        .unwrap()
        .for_model()
        .iter()
        .map(|m| m.estimate_tokens())
        .sum();
    let (context, raw_overhead, density) = crate::economy::prompt_now(&agent, &route, wire);
    assert_eq!(
        density.scale(raw_overhead),
        2_000,
        "the system prompt's 1000 estimated tokens, scaled"
    );
    assert!(context > 50_000, "{context}");
    let verdict = plan(
        &session,
        &agent,
        &route,
        Moment::Step,
        &Stats::default(),
        false,
    )
    .map(|p| p.decision.verdict);
    assert_eq!(verdict, Some(Verdict::Forced(cost::Ceiling::Window)));
}

/// The next response is held to what the cache kept before the cut, counted in the
/// provider's tokens. The last prompt less the whole history's `chars/4` estimate (the
/// "overhead") swallows both the estimate's error (dense text: twice) and what the
/// history grew by since that request, and told the evidence a wrong prefix.
#[tokio::test]
async fn a_cut_is_observed_at_the_provider_tokens_before_it() {
    let (core, _mock, _tmp, id) =
        crate::session::session_tests::setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    {
        let mut hist = agent.history.lock().unwrap();
        hist.push(Message::user("p".repeat(40_000)));
        hist.push(call("old", "grep", serde_json::json!({})));
        hist.push(Message::tool_result(
            CallId::new("old"),
            "x".repeat(80_000),
            false,
        ));
        hist.push(Message::user("next"));
    }
    let sent = pled_harness_provider::CompletionRequest {
        model: route.model.clone(),
        system_static: "s".repeat(4_000),
        messages: agent.history.lock().unwrap().for_request(),
        ..Default::default()
    };
    // What precedes the cut: the system prompt (1,000 estimated) and two messages.
    let before_cut: u32 = 1_000
        + sent.messages[..2]
            .iter()
            .map(|m| m.estimate_tokens())
            .sum::<u32>();
    crate::economy::note_request(&agent, &route, &sent);
    // Dense text: the provider counts twice what `chars/4` says.
    let usage = pled_harness_types::Usage {
        input_tokens: u64::from(sent.estimate_input_tokens()) * 2,
        ..Default::default()
    };
    agent.note_request_usage(&usage);
    crate::economy::note_usage(&agent, &usage);
    crate::cache_profile::observe_response(
        &session,
        &agent,
        &route,
        &usage,
        tokio::time::Instant::now(),
    );
    {
        // Growth since that request, which the old overhead sum would have eaten.
        let mut hist = agent.history.lock().unwrap();
        hist.push(call("new", "read", serde_json::json!({})));
        hist.push(Message::tool_result(
            CallId::new("new"),
            "y".repeat(32_000),
            false,
        ));
    }
    crate::context_breakdown::stub_results(&session, &agent, &HashSet::from([CallId::new("old")]))
        .await;
    assert_eq!(
        agent.cache_obs.available_prefix(&route, 0),
        u64::from(before_cut) * 2
    );
}

/// The history a compaction leaves is what its split really keeps: a recent edit's
/// result stays out of the summary even when it is older than the kept messages.
#[tokio::test(flavor = "multi_thread")]
async fn the_compacted_tail_is_what_the_split_keeps() {
    let (core, _mock, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.context.keep_recent_messages = 4;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    {
        let mut hist = agent.history.lock().unwrap();
        // ~500 tokens: worth a summary, unlike a one-word request.
        hist.push(Message::user("g".repeat(2_000)));
        hist.push(call("e1", "edit", serde_json::json!({"path": "a.rs"})));
        // ~2K tokens: the edit's result, older than the last four messages.
        hist.push(Message::tool_result(
            CallId::new("e1"),
            "y".repeat(8_000),
            false,
        ));
        for _ in 0..4 {
            hist.push(Message::assistant_text("step"));
            hist.push(Message::user("ok"));
        }
    }
    let snap = snapshot(&agent, &[]);
    let forecast = compaction::preview(
        &session,
        &agent.info().model,
        &snap.rows,
        None,
        0,
        compaction::Density(1.0),
        0.85,
    );
    assert!(forecast.tail >= 2_000, "{}", forecast.tail);
    assert_eq!(forecast.folded, 1);
}

/// The in-place summary keeps the agent's effort (changing it would break the cache it
/// reads), so the model reasons before it writes, and that output is billed on top of
/// the summary text: what the route's last step produced stands for it, up to the
/// request's own output cap.
#[tokio::test]
async fn a_hot_summary_is_quoted_with_the_reasoning_it_will_bill() {
    let (core, _mock, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.pricing
            .insert("mock-model".into(), priced(3.0, 0.30, 3.75));
        cfg.context.compaction_model = Some("mock/mock-model".into());
        cfg.context.keep_recent_messages = 2;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    {
        let mut hist = agent.history.lock().unwrap();
        hist.push(Message::user("f".repeat(2_000)));
        hist.push(call("g", "grep", serde_json::json!({})));
        hist.push(Message::tool_result(
            CallId::new("g"),
            "x".repeat(12_000),
            false,
        ));
        hist.push(Message::user("keep this"));
        hist.push(Message::assistant_text("tail"));
    }
    let snap = snapshot(&agent, &[]);
    let preview = compaction::preview(
        &session,
        &route,
        &snap.rows,
        None,
        0,
        compaction::Density(1.0),
        0.85,
    );
    assert!(preview.folded > 0);
    crate::economy::note_request(&agent, &route, &CompletionRequest::default());
    let quote = |thought: u32| {
        // A step's output is mostly what the user reads and the calls it makes: only
        // the reported thinking is what a summary request would repeat.
        let mut state = agent.economy.lock(agent.compaction_generation());
        state.last_output = thought + 50_000;
        state.last_reasoning = thought;
        drop(state);
        let choice = compaction::select(&session, &agent, &preview, false, &route, true, 20_000);
        assert!(choice.hot);
        choice.quote.unwrap().output
    };
    let text = quote(0);
    assert!(text > 0);
    assert_eq!(quote(2_000), text + 2_000);
    assert_eq!(
        quote(100_000),
        8_192,
        "the request's own cap bounds the bill"
    );
    // What another route's last step thought is not this route's.
    quote(2_000);
    agent
        .economy
        .lock(agent.compaction_generation())
        .last
        .as_mut()
        .unwrap()
        .route = ModelRoute::new("other", "m");
    let choice = compaction::select(&session, &agent, &preview, false, &route, true, 20_000);
    assert_eq!(choice.quote.unwrap().output, text);
}

#[tokio::test]
async fn compaction_plan_prices_the_next_request_in_provider_tokens() {
    use crate::compaction::compaction_tests::SUMMARY;
    use pled_harness_provider::mock::MockResponse;

    // At 25,600 tokens the ceiling wins. Just below it, the two kept messages
    // save ~7.5K / ~7K per request against a summary costing ~48K / ~17K
    // input equivalents (output costs 4x). The sparse tail only fits when scaled.
    for (density, fold, tail, pays_at) in [(2.0, 7_800, 2_000, 7), (0.5, 18_200, 16_000, 3)] {
        let (core, mock, _tmp, id) =
            crate::session::session_tests::setup_test_session_with(|cfg| {
                cfg.pricing
                    .insert("mock-model".into(), priced(1.0, 1.0, 1.0));
                cfg.context.compaction_model = Some("mock/mock-model".into());
                cfg.context.compaction_threshold = Some(0.8);
                cfg.context.keep_recent_messages = 2;
                cfg.context.economy.time_weight = 0.0;
            })
            .await;
        let session = core.session(&id).unwrap();
        let agent = session.main_agent().unwrap();
        let route = agent.info().model;
        let mut request = CompletionRequest {
            model: route.model.clone(),
            system_static: "s".repeat(4_000),
            messages: {
                let mut history = agent.history.lock().unwrap();
                for size in [fold, tail, tail] {
                    history.push(Message::user("x".repeat(size * 4)));
                }
                history.for_request()
            },
            ..Default::default()
        };
        let build = |request: &CompletionRequest, horizon| {
            crate::economy::note_request(&agent, &route, request);
            crate::economy::note_usage(
                &agent,
                &pled_harness_types::Usage {
                    input_tokens: (f64::from(request.estimate_input_tokens()) * density) as u64,
                    ..Default::default()
                },
            );
            {
                let mut state = agent.economy.lock(agent.compaction_generation());
                state.growth = 0;
                state.phase = Phase::Requested;
                state.remaining = Some((horizon, state.requests));
            }
            plan(
                &session,
                &agent,
                &route,
                Moment::TurnStart { cold: true },
                &Stats::default(),
                false,
            )
            .unwrap()
        };
        assert_eq!(
            build(&request, 1).decision.verdict,
            Verdict::Forced(cost::Ceiling::Window)
        );
        request.system_static.truncate(3_992);
        assert_eq!(build(&request, pays_at - 1).decision.verdict, Verdict::Keep);
        let plan = build(&request, pays_at);
        assert_eq!(plan.decision.verdict, Verdict::Compact, "{}", plan.decision);
        let inputs = plan.inputs.as_ref().unwrap();
        let predicted = inputs.compacted;
        let quote = inputs.summary.unwrap();

        // Match the forecast body budget; the model's actual verbosity is unknown.
        mock.push(MockResponse::Text(format!("{SUMMARY:x<16000}")));
        let out = execute(
            &session,
            &agent,
            &route,
            plan,
            None,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(out.changed);
        request.messages = agent.history.lock().unwrap().for_request();
        let next = (f64::from(request.estimate_input_tokens()) * density) as u32;
        assert_eq!(predicted, next, "density={density}");
        assert_eq!(session.snapshot().usage.context_tokens, next);
        let sent = mock.requests()[0].estimate_input_tokens();
        assert_eq!(quote.input, (f64::from(sent) * density) as u32);
        assert_eq!(quote.output, (4_000.0 * density) as u32);
    }
}

#[tokio::test]
async fn the_summary_quote_matches_the_request_actually_sent() {
    use pled_harness_provider::mock::MockResponse;
    use pled_harness_types::{ModelFlags, ModelInfo, ZdrMode};

    for (write, explicit, zdr, expected) in [
        (0.05, false, false, "mock-flash"),
        (80.0, false, false, "mock-model"),
        (80.0, true, false, "mock-flash"),
        (0.05, true, true, "mock-model"),
    ] {
        let (core, mock, _tmp, id) =
            crate::session::session_tests::setup_test_session_with(|cfg| {
                cfg.pricing
                    .insert("mock-model".into(), priced(3.0, 0.30, 3.75));
                cfg.pricing
                    .insert("mock-flash".into(), priced(0.1, 0.01, write));
                cfg.context.economy.time_weight = 0.0;
                cfg.context.keep_recent_messages = 2;
                if explicit {
                    cfg.context.compaction_model = Some("mock/mock-flash".into());
                }
                cfg.zdr = ZdrMode::Session;
            })
            .await;
        let session = core.session(&id).unwrap();
        let agent = session.main_agent().unwrap();
        let route = agent.info().model;
        // The small Flash window holds the capped transcript, not the entire history.
        session.providers.catalog_cache().seed_memory_cache(
            "mock",
            pled_harness_types::now_ms() / 1000,
            vec![ModelInfo {
                route: ModelRoute::new("mock", "mock-flash"),
                context_window: Some(22_000),
                intelligence: Some(20.0),
                ..Default::default()
            }],
        );
        if zdr {
            session
                .set_model_flags(
                    route.to_string(),
                    ModelFlags {
                        zdr_capable: true,
                        ..Default::default()
                    },
                )
                .unwrap();
            session.set_zdr(true).unwrap();
        }
        let prefix = CompletionRequest {
            model: route.model.clone(),
            ..Default::default()
        };
        let sent = {
            let mut hist = agent.history.lock().unwrap();
            hist.summary = Some(format!(
                "old body{}stale pins",
                crate::compaction::PINNED_MARKER
            ));
            hist.push(Message::user("fold this"));
            hist.push(call("g", "grep", serde_json::json!({"pattern": "x"})));
            hist.push(Message::tool_result(
                CallId::new("g"),
                "x".repeat(60_000),
                false,
            ));
            hist.push(Message::user("keep this"));
            hist.push(Message::assistant_text("tail".repeat(500)));
            CompletionRequest {
                messages: hist.for_model(),
                ..prefix.clone()
            }
        };
        super::super::note_request(&agent, &route, &sent);
        {
            let mut state = agent.economy.lock(agent.compaction_generation());
            state.growth = 0;
            state.phase = Phase::Requested;
            state.remaining = Some((100, state.requests));
        }
        let plan = plan(
            &session,
            &agent,
            &route,
            Moment::Delegation { p_cold: 1.0 },
            &Stats::default(),
            false,
        )
        .unwrap();
        assert_eq!(plan.decision.verdict, Verdict::Compact, "{}", plan.decision);
        let forecast = plan.inputs.as_ref().unwrap().summary.unwrap();
        mock.push(MockResponse::Text(
            crate::compaction::compaction_tests::SUMMARY.into(),
        ));
        let cached = crate::compaction::Cached {
            prefix: &prefix,
            route: &route,
        };
        let out = execute(
            &session,
            &agent,
            &route,
            plan,
            Some(cached),
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(out.summary_requests, 1);
        let reqs = mock.requests();
        assert_eq!(reqs.len(), 1);
        let actual = &reqs[0];
        assert_eq!(actual.model, expected);
        assert_eq!(forecast.input, actual.estimate_input_tokens());
        assert_eq!(
            forecast.rates.tariff,
            cost::Tariff::Api(cost::Prices(session.config.pricing[expected]))
        );
        let actual_usage = session.usage.read().unwrap().clone();
        assert_eq!(
            (actual_usage.input, actual_usage.output, actual_usage.turns),
            (100, 20, 0)
        );
        let billed = session.config.pricing[expected].cost_usd(&pled_harness_types::Usage {
            input_tokens: 100,
            output_tokens: 20,
            ..Default::default()
        });
        assert_eq!(
            actual_usage.cost_usd,
            Some(billed),
            "bill reported usage, not the forecast"
        );
        let (stored, requests) = session.store.usage_with_requests(&id).await.unwrap();
        assert_eq!(
            (stored.cost_usd, stored.turns, requests),
            (Some(billed), 0, 1)
        );
        assert_eq!((stored.input, stored.output), (100, 20));
        if expected == "mock-flash" {
            assert_eq!(forecast.reusable, 0);
            let text = actual.messages[0].text();
            assert!(text.contains("old body") && text.contains("fold this"));
            assert!(!text.contains("stale pins") && !text.contains("keep this"));
            assert!(forecast.input < 2_000);
        } else {
            assert_eq!(forecast.reusable, sent.estimate_input_tokens());
        }
    }
}

#[tokio::test]
async fn live_plan_decisions_use_the_endpoint_unit_and_never_bill_reference_prices() {
    use pled_harness_types::{BillingUnit, ModelInfo, PriceKind, ProviderConfig};
    for (url, unit) in [
        (
            "https://api.synthetic.new/openai/v1",
            BillingUnit::PlanRequests,
        ),
        (
            "https://api.z.ai/api/coding/paas/v4",
            BillingUnit::PlanTokens,
        ),
        ("https://opencode.ai/zen/go/v1", BillingUnit::Unknown),
    ] {
        let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
            cfg.providers.insert(
                "mock".into(),
                ProviderConfig {
                    base_url: url.into(),
                    ..Default::default()
                },
            );
            cfg.context.economy.time_weight = 0.0;
        })
        .await;
        let session = core.session(&id).unwrap();
        let agent = session.main_agent().unwrap();
        let route = agent.info().model;
        session.providers.catalog_cache().seed_memory_cache(
            "mock",
            pled_harness_types::now_ms() / 1000,
            vec![ModelInfo {
                route: route.clone(),
                price_kind: PriceKind::PlanReference,
                pricing: Some(priced(2.0, 0.1, 2.5)),
                ..Default::default()
            }],
        );
        let result = plan(
            &session,
            &agent,
            &route,
            Moment::Step,
            &Stats::default(),
            false,
        )
        .unwrap();
        let inputs = result.inputs.unwrap();
        assert_eq!(inputs.tariff.billing(), unit, "{url}");
        assert_eq!(session.billing_pricing(&route), None);
        if unit == BillingUnit::PlanRequests {
            assert_eq!(result.decision.keep, f64::from(inputs.horizon));
        }
    }
}

#[tokio::test]
async fn missing_prices_and_disabled_economy_still_enforce_the_ceiling() {
    for enabled in [true, false] {
        let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
            cfg.context.economy.enabled = enabled;
            if !enabled {
                cfg.pricing
                    .insert("mock-model".into(), priced(1.0, 0.1, 1.25));
            }
        })
        .await;
        let session = core.session(&id).unwrap();
        let agent = session.main_agent().unwrap();
        let route = agent.info().model;
        let verdict = || {
            plan(
                &session,
                &agent,
                &route,
                Moment::Step,
                &Stats::default(),
                false,
            )
            .map(|p| p.decision.verdict)
        };
        assert_eq!(verdict(), None);
        agent
            .history
            .lock()
            .unwrap()
            .push(Message::user("x".repeat(140_000)));
        assert_eq!(verdict(), Some(Verdict::Forced(cost::Ceiling::Window)));
    }
}

#[tokio::test]
async fn a_route_switch_discards_the_old_hint_and_progress() {
    let (core, _, _tmp, id) = crate::session::session_tests::setup_test_session_with(|cfg| {
        cfg.pricing
            .insert("mock-model".into(), priced(1.0, 0.1, 1.25));
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let old = ModelRoute::new("old", "mock-model");
    let route = agent.info().model;
    let req = CompletionRequest::default();
    super::super::note_request(&agent, &old, &req);
    agent.economy.lock(0).remaining = Some((50, 1));
    super::super::note_request(&agent, &route, &req);
    let stats = Stats::from_samples(pled_harness_store::economy::EconomySamples {
        requests_per_turn: [
            (route.to_string(), vec![4, 5, 6]),
            (old.to_string(), vec![40, 50, 60]),
        ]
        .into(),
        ..Default::default()
    });
    let planned = plan(&session, &agent, &route, Moment::Step, &stats, false).unwrap();
    assert_eq!(planned.inputs.unwrap().horizon, 9);
    agent.economy.lock(0).remaining = Some((1, 1));
    let planned = plan(&session, &agent, &route, Moment::Step, &stats, false).unwrap();
    assert_eq!(planned.inputs.unwrap().horizon, 9);
}
