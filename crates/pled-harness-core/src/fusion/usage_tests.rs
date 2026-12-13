//! `[ui.fusion]` runs several paid calls inside one persisted turn.

use std::sync::Arc;

use futures::{StreamExt, stream};
use pled_harness_config::Paths;
use pled_harness_plugin::marketplace::{HttpFetcher, Marketplace};
use pled_harness_provider::{EventStream, ProviderError};
use pled_harness_types::{
    Attach, Event, PriceStep, PriceSteps, Pricing, StopReason, StreamEvent, TurnStop, Usage,
};

use super::{Cast, Harness, PAIR, Script, harness, run_turn};
use crate::core::{Core, CoreDeps};
use crate::session::Session;

fn charged_text(text: &str, input_tokens: u64) -> EventStream {
    Script::events(vec![
        StreamEvent::TextDelta { text: text.into() },
        StreamEvent::Usage(Usage {
            input_tokens,
            ..Usage::default()
        }),
        StreamEvent::MessageEnd {
            stop: StopReason::EndTurn,
        },
    ])
}

fn priced_cast() -> Cast {
    let planner = Pricing {
        input_per_m: 10.0,
        output_per_m: 20.0,
        steps: PriceSteps::from_steps([PriceStep {
            above_input_tokens: 150_000,
            input_per_m: 30.0,
            ..PriceStep::default()
        }]),
        ..Pricing::default()
    };
    let implementer = Pricing {
        input_per_m: 5.0,
        output_per_m: 8.0,
        ..Pricing::default()
    };
    let primary = Pricing {
        input_per_m: 1.0,
        ..Pricing::default()
    };
    Cast {
        pricing: [
            ("expensive-model".into(), planner),
            ("cheap-model".into(), implementer),
            ("primary-model".into(), primary),
        ]
        .into(),
        ..Cast::default()
    }
}

/// Start a fresh core over the same store, with no resident session to reattach to.
async fn resume(session: &Session) -> Arc<Session> {
    let paths = Paths::under(&session.meta().cwd);
    let tools = session.tools.read().unwrap().clone();
    let core = Core::new(CoreDeps {
        marketplace: Arc::new(Marketplace::new(
            Arc::new(HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        paths,
        tools,
        config: session.config.clone(),
        providers: session.providers.clone(),
        store: session.store.clone(),
        tasks: session.tasks.clone(),
        mcp: session.mcp.clone(),
        plugins: session.plugins.clone(),
        app_version: session.app_version.clone(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    })
    .await;
    let id = core
        .open_session(Attach::Resume {
            session: session.id.clone(),
        })
        .await
        .unwrap();
    core.session(&id).unwrap()
}

fn calls(h: &Harness) -> Vec<serde_json::Value> {
    crate::session::session_tests::measurements_tests::records(&h._temp.path().join("fusion.db"))
        .into_iter()
        .filter(|row| row["type"] == "request")
        .collect()
}

async fn assert_settled(h: &Harness, usage: Usage, requests: u64, cost: f64, unpriced: u32) {
    let live = &h.session;
    let (stored, count) = live.store.usage_with_requests(&live.id).await.unwrap();
    assert_eq!(count, requests, "stored requests");
    let records = calls(h);
    assert_eq!(records.len() as u64, requests);
    let mut measured = 0.0;
    let mut unknown = 0;
    for row in &records {
        assert_eq!(row["requests"], 1);
        assert_eq!(row["transport"], "native");
        assert!(row["duration_ms"].is_u64());
        if let Some(price) = row["cost_usd"].as_f64() {
            assert_eq!(row["price_source"], "api");
            assert_eq!(row["price_tier"], 0);
            measured += price;
        } else {
            assert_eq!(row["price_source"], "unknown");
            assert!(row["price_tier"].is_null());
            unknown += 1;
        }
        assert_eq!(row["estimated"], row["input"] == 0 && row["output"] == 0);
    }
    assert_eq!(unknown, unpriced);
    assert!((measured - cost).abs() < 1e-12, "{records:?}");
    let resumed = resume(live).await;
    for session in [live, &resumed] {
        let report = session.accounting.report();
        assert_eq!(report.requests_seen(), requests);
        assert_eq!(report.reported_input, usage.input_tokens);
        assert_eq!(report.reported_output, usage.output_tokens);
        assert_eq!(report.cache_read, usage.cache_read_tokens);
    }
    for totals in [live.snapshot().usage, stored, resumed.snapshot().usage] {
        assert_eq!(totals.turns, 1);
        assert_eq!(totals.input, usage.input_tokens);
        assert_eq!(totals.output, usage.output_tokens);
        assert_eq!(totals.reasoning, usage.reasoning_tokens);
        assert_eq!(totals.cache_read, usage.cache_read_tokens);
        assert_eq!(totals.cache_write, usage.cache_write_tokens);
        assert_eq!(totals.unpriced_requests, unpriced);
        assert!(
            (totals.cost_usd.unwrap() - cost).abs() < 1e-12,
            "{totals:?}"
        );
    }
}

#[tokio::test]
async fn fusion_prices_each_planner_call_before_the_implementer_and_resume() {
    for (known, cost, unpriced) in [(true, 2.05, 0), (false, 0.05, 2)] {
        let mut cast = priced_cast();
        if !known {
            cast.pricing.remove("expensive-model");
        }
        // A refused write returns a tool result, so the planner gets another call.
        let first = Script::events(vec![StreamEvent::Usage(Usage {
            input_tokens: 100_000,
            ..Usage::default()
        })]);
        cast.planner = vec![
            Box::pin(first.chain(Script::call_step("edit-1", "edit", serde_json::json!({})))),
            charged_text("plan", 100_000),
        ];
        cast.cheap.push(charged_text("done", 10_000));
        let (h, _) = harness(Some(PAIR), cast).await;
        let mut events = h.session.events.subscribe();
        assert_eq!(run_turn(&h, "go").await, TurnStop::Completed);
        // Neither request crosses the 150k tier. The agent's $1/M applies to neither half.
        let mut planner_steps = Vec::new();
        while let Ok((_, event)) = events.try_recv() {
            if let Event::UsageUpdated(u) = event
                && u.turns == 0
                && matches!(u.input, 100_000 | 200_000)
            {
                planner_steps.push((u.input, u.cost_usd, u.unpriced_requests));
            }
        }
        let expected = if known {
            [(100_000, Some(1.0), 0), (200_000, Some(2.0), 0)]
        } else {
            [(100_000, None, 1), (200_000, None, 2)]
        };
        assert_eq!(planner_steps, expected);
        let records = calls(&h);
        assert_eq!(records.len(), 3);
        for row in &records[..2] {
            assert_eq!(row["kind"], "fusion");
            assert_eq!(row["route"], PAIR.0);
            assert_eq!(row["input"], 100_000);
            assert_eq!(row["cost_usd"].as_f64(), known.then_some(1.0));
        }
        assert_eq!(records[2]["kind"], "turn");
        assert_eq!(records[2]["route"], PAIR.1);
        let usage = Usage {
            input_tokens: 210_000,
            ..Usage::default()
        };
        assert_settled(&h, usage, 3, cost, unpriced).await;
    }
}

#[tokio::test]
async fn fusion_marks_a_planner_reply_without_usage_as_incomplete() {
    let mut cast = priced_cast();
    cast.planner = vec![
        Script::call_step("edit-1", "edit", serde_json::json!({})),
        charged_text("plan", 100_000),
    ];
    cast.cheap.push(charged_text("done", 10_000));
    let (h, _) = harness(Some(PAIR), cast).await;
    assert_eq!(run_turn(&h, "go").await, TurnStop::Completed);
    let usage = Usage {
        input_tokens: 110_000,
        ..Usage::default()
    };
    assert_settled(&h, usage, 3, 1.05, 1).await;
}

/// The second output snapshot replaces 2 with 7, but neither repeats the input.
fn partial() -> EventStream {
    Script::events(vec![
        StreamEvent::Usage(Usage {
            input_tokens: 40_000,
            cache_read_tokens: 5_000,
            cache_write_tokens: 1_000,
            ..Usage::default()
        }),
        StreamEvent::Usage(Usage {
            output_tokens: 2,
            ..Usage::default()
        }),
        StreamEvent::Usage(Usage {
            output_tokens: 7,
            reasoning_tokens: 3,
            ..Usage::default()
        }),
    ])
}

fn expected_partial(input_tokens: u64) -> Usage {
    Usage {
        input_tokens,
        output_tokens: 7,
        reasoning_tokens: 3,
        cache_read_tokens: 5_000,
        cache_write_tokens: 1_000,
    }
}

#[tokio::test]
async fn fusion_completed_streams_merge_snapshots_even_for_an_unpriced_implementer() {
    let answer = |text: &str| -> EventStream {
        Box::pin(partial().chain(Script::events(vec![
            StreamEvent::TextDelta { text: text.into() },
            StreamEvent::MessageEnd {
                stop: StopReason::EndTurn,
            },
        ])))
    };
    let mut cast = priced_cast();
    cast.pricing.remove("cheap-model");
    cast.planner.push(answer("plan"));
    cast.cheap.push(answer("done"));
    let (h, _) = harness(Some(PAIR), cast).await;
    assert_eq!(run_turn(&h, "go").await, TurnStop::Completed);
    let trace = h.agent.fusion_trace().unwrap();
    let step = expected_partial(40_000);
    assert_eq!(trace.planner_usage, step);
    assert_eq!(trace.implementer_usage, step);
    assert_settled(&h, step + step, 2, 0.40014, 1).await;
}

fn failed() -> EventStream {
    let error = ProviderError::Transport("lost".into());
    Box::pin(partial().chain(stream::iter([Err(error)])))
}

#[tokio::test]
async fn fusion_uses_the_served_model_even_when_the_stream_fails() {
    let announced = |model: &str| {
        Script::events(vec![StreamEvent::MessageStart {
            model: Some(model.into()),
        }])
    };
    let mut cast = priced_cast();
    cast.planner.push(Box::pin(
        announced("cheap-model").chain(charged_text("plan", 100_000)),
    ));
    cast.cheap
        .push(Box::pin(announced("expensive-model").chain(failed())));
    let (h, _) = harness(Some(PAIR), cast).await;
    assert!(matches!(run_turn(&h, "go").await, TurnStop::Failed { .. }));
    assert_settled(&h, expected_partial(140_000), 2, 0.90014, 0).await;
    let records = calls(&h);
    assert_eq!(records[0]["route"], "planner/cheap-model");
    assert_eq!(records[1]["route"], "cheap/expensive-model");
    assert_eq!(records[1]["output"], 7);
}

#[tokio::test]
async fn fusion_error_after_output_without_usage_keeps_the_request_unpriced() {
    for planner in [true, false] {
        let partial: EventStream = Box::pin(stream::iter([
            Ok(StreamEvent::TextDelta {
                text: "part".into(),
            }),
            Err(ProviderError::Transport("lost".into())),
        ]));
        let mut cast = priced_cast();
        let (input_tokens, cost) = if planner {
            cast.planner.push(partial);
            cast.primary.push(charged_text("fallback", 10_000));
            (10_000, 0.01)
        } else {
            cast.planner.push(charged_text("plan", 100_000));
            cast.cheap.push(partial);
            (100_000, 1.0)
        };
        let (h, _) = harness(Some(PAIR), cast).await;
        let stop = run_turn(&h, "go").await;
        assert_eq!(matches!(stop, TurnStop::Completed), planner);
        let usage = Usage {
            input_tokens,
            ..Usage::default()
        };
        assert_settled(&h, usage, 2, cost, 1).await;
    }
}

#[tokio::test]
async fn fusion_failed_planner_and_primary_fallback_are_billed_separately() {
    let mut cast = priced_cast();
    cast.planner.push(failed());
    cast.primary.push(charged_text("fallback", 10_000));
    let (h, _) = harness(Some(PAIR), cast).await;
    assert_eq!(run_turn(&h, "go").await, TurnStop::Completed);
    assert_settled(&h, expected_partial(50_000), 2, 0.41014, 0).await;
}

#[tokio::test]
async fn fusion_failed_implementer_keeps_its_own_rate_and_partial_usage() {
    let mut cast = priced_cast();
    cast.planner.push(charged_text("plan", 100_000));
    cast.cheap.push(failed());
    let (h, _) = harness(Some(PAIR), cast).await;
    assert!(matches!(run_turn(&h, "go").await, TurnStop::Failed { .. }));
    assert_settled(&h, expected_partial(140_000), 2, 1.200056, 0).await;
}

#[tokio::test]
async fn fusion_interrupted_stream_settles_only_the_observed_snapshots() {
    for planner in [true, false] {
        let mut cast = priced_cast();
        // The next poll proves all three usage events have been consumed.
        let (sent, received) = tokio::sync::oneshot::channel();
        let paused: EventStream = Box::pin(partial().chain(stream::once(async move {
            sent.send(()).unwrap();
            std::future::pending().await
        })));
        let (input, requests, cost) = if planner {
            cast.planner.push(paused);
            (40_000, 1, 0.40014)
        } else {
            cast.planner.push(charged_text("plan", 100_000));
            cast.cheap.push(paused);
            (140_000, 2, 1.200056)
        };
        let (h, _) = harness(Some(PAIR), cast).await;
        let mut turn = std::pin::pin!(run_turn(&h, "go"));
        tokio::select! {
            result = received => result.unwrap(),
            stop = &mut turn => panic!("ended before the interrupt: {stop:?}"),
        }
        h.session.interrupt();
        assert_eq!(turn.await, TurnStop::Interrupted);
        assert_settled(&h, expected_partial(input), requests, cost, 0).await;
    }
}
