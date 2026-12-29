use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_provider::{CompletionRequest, EventStream, Provider, ProviderError};
use pled_harness_types::{
    Attach, CallId, ContentBlock, Message, ModelInfo, ModelRoute, Role, StopReason, StreamEvent,
    Usage,
};

use super::SUMMARY;
use crate::compaction::{self, Cached};
use crate::economy;
use crate::session::session_tests::{build_test_core_with, setup_test_session_with};

#[tokio::test]
async fn after_step_sizes_the_next_request_in_provider_tokens() {
    // Dense: 2 * (15,000 + 1,000) = 32,000; all six messages cannot be kept.
    // Sparse: (56,000 + 1,000) / 2 = 28,500; the six-message tail fits.
    for (density, count, chars, kept) in [(2.0, 6, 10_000, 3), (0.5, 8, 28_000, 6)] {
        let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
            cfg.context.economy.enabled = false;
            cfg.context.compaction_threshold = Some(0.8);
            // The fold aims at the target: here the ceiling itself, so the tail is what
            // the ceiling lets through (the target's headroom is `pipeline_tests`).
            cfg.context.compaction_target_ratio = 0.8;
            cfg.context.keep_recent_messages = 6;
        })
        .await;
        let session = core.session(&id).unwrap();
        let agent = session.main_agent().unwrap();
        let route = agent.info().model;
        let mut request = CompletionRequest {
            model: route.model.clone(),
            system_static: "s".repeat(4_000),
            ..Default::default()
        };
        {
            let mut history = agent.history.lock().unwrap();
            for i in 0..count {
                history.push(Message::user(i.to_string().repeat(chars)));
            }
            request.messages = history.for_request();
        }
        economy::note_request(&agent, &route, &request);
        let usage = Usage {
            input_tokens: (f64::from(request.estimate_input_tokens()) * density) as u64,
            ..Usage::default()
        };
        agent.note_request_usage(&usage);
        economy::note_usage(&agent, &usage);
        mock.push(MockResponse::Text(SUMMARY.into()));
        economy::after_step(
            &session,
            &agent,
            &route,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await;

        request.messages = agent.history.lock().unwrap().for_request();
        assert!(request.messages[0].text().contains(SUMMARY), "{density}");
        assert_eq!(request.messages.len(), kept + 1);
        assert_eq!(
            request.messages[1].text(),
            (count - kept).to_string().repeat(chars)
        );
        let next = (f64::from(request.estimate_input_tokens()) * density) as u32;
        assert!(next < 25_600);
        assert_eq!(session.snapshot().usage.context_tokens, next);
    }
}

/// Six large text messages all inside the kept tail, over the ceiling but inside the
/// window: shake has nothing to stub and nothing is older than the tail. The forced
/// compaction folds into the tail until the prompt fits the ceiling, rather than asking
/// for a summary of an empty prefix on every step.
#[tokio::test]
async fn a_forced_compaction_folds_into_a_tail_that_alone_is_over_the_ceiling() {
    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.context.economy.enabled = false;
        cfg.context.compaction_threshold = Some(0.5);
        // The fold aims at the target: here the ceiling itself.
        cfg.context.compaction_target_ratio = 0.5;
        cfg.context.keep_recent_messages = 6;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let mut request = CompletionRequest {
        model: route.model.clone(),
        system_static: "s".repeat(4_000),
        ..Default::default()
    };
    {
        let mut history = agent.history.lock().unwrap();
        // 6 x 3,000 tokens + 1,000 of system prompt: 19,000 against a 16,000 ceiling.
        for i in 0..6 {
            history.push(Message::user(i.to_string().repeat(12_000)));
        }
        request.messages = history.for_request();
    }
    economy::note_request(&agent, &route, &request);
    let usage = Usage {
        input_tokens: u64::from(request.estimate_input_tokens()),
        ..Usage::default()
    };
    agent.note_request_usage(&usage);
    economy::note_usage(&agent, &usage);
    mock.push(MockResponse::Text(SUMMARY.into()));
    economy::after_step(
        &session,
        &agent,
        &route,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;

    assert_eq!(mock.requests().len(), 1, "one summary, not one per step");
    request.messages = agent.history.lock().unwrap().for_request();
    assert!(request.messages[0].text().contains(SUMMARY));
    assert_eq!(request.messages.len(), 3 + 1);
    assert!(request.estimate_input_tokens() <= 16_000);
}

/// What cannot shrink is not paid for: one message over the ceiling has no older part,
/// so no summary is requested, the history stays, and the user is told once.
#[tokio::test]
async fn a_forced_compaction_that_cannot_shrink_asks_for_nothing_and_says_so_once() {
    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.context.economy.enabled = false;
        cfg.context.compaction_threshold = Some(0.5);
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let mut request = CompletionRequest {
        model: route.model.clone(),
        ..Default::default()
    };
    {
        let mut history = agent.history.lock().unwrap();
        history.push(Message::user("x".repeat(80_000)));
        request.messages = history.for_request();
    }
    economy::note_request(&agent, &route, &request);
    let usage = Usage {
        input_tokens: u64::from(request.estimate_input_tokens()),
        ..Usage::default()
    };
    agent.note_request_usage(&usage);
    economy::note_usage(&agent, &usage);
    for _ in 0..3 {
        economy::after_step(
            &session,
            &agent,
            &route,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await;
    }
    assert!(mock.requests().is_empty());
    assert_eq!(agent.history.lock().unwrap().messages.len(), 1);
    let notices = agent
        .transcript
        .lock()
        .unwrap()
        .tail
        .iter()
        .filter(|item| {
            matches!(&item.kind, pled_harness_types::TranscriptKind::Notice { text, .. }
                if text.contains("nothing more can be folded"))
        })
        .count();
    assert_eq!(notices, 1);
}

#[tokio::test]
async fn after_step_stops_shaking_when_the_scaled_request_fits() {
    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.context.economy.enabled = false;
        cfg.context.compaction_threshold = Some(0.8);
        cfg.context.keep_recent_turns = 1;
        cfg.context.keep_recent_messages = 1;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let mut request = CompletionRequest {
        model: route.model.clone(),
        system_static: "s".repeat(4_000),
        ..Default::default()
    };
    {
        let mut history = agent.history.lock().unwrap();
        for (name, chars) in [("old", 128_000), ("recent", 80_000)] {
            let id = CallId::new(name);
            history.push(Message::user(name));
            history.push(Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: id.clone(),
                    name: "grep".into(),
                    input: serde_json::json!({}),
                }],
            ));
            history.push(Message::tool_result(id, "x".repeat(chars), false));
        }
        history.push(Message::user("now"));
        request.messages = history.for_request();
    }
    economy::note_request(&agent, &route, &request);
    economy::note_usage(
        &agent,
        &Usage {
            input_tokens: u64::from(request.estimate_input_tokens() / 2),
            ..Usage::default()
        },
    );
    economy::after_step(
        &session,
        &agent,
        &route,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    request.messages = agent.history.lock().unwrap().for_request();
    assert!(mock.requests().is_empty());
    assert!(request.messages[2].estimate_tokens() < 200);
    assert_eq!(request.messages[5].estimate_tokens(), 20_000);
    assert!(request.estimate_input_tokens() / 2 <= 12_800);
}

struct SummaryStreams {
    hot: (&'static str, StopReason),
    transcript: (&'static str, StopReason),
}

#[async_trait]
impl Provider for SummaryStreams {
    fn id(&self) -> &str {
        "mock"
    }

    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
        let (reply, input_tokens) = if req.max_output_tokens.is_some() {
            (&self.hot, 100)
        } else {
            assert!(req.messages[0].text().contains("<conversation>"));
            (&self.transcript, 50)
        };
        let events = [
            StreamEvent::TextDelta {
                text: reply.0.into(),
            },
            StreamEvent::MessageEnd {
                stop: reply.1.clone(),
            },
            // Some adapters report usage after the stop reason.
            StreamEvent::Usage(Usage {
                input_tokens,
                output_tokens: 7,
                ..Usage::default()
            }),
        ];
        Ok(Box::pin(futures::stream::iter(events.into_iter().map(Ok))))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![self.model_info("mock-model")])
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        MockProvider::new(self.id()).model_info(model)
    }
}

async fn session_with_streams(
    streams: SummaryStreams,
) -> (tempfile::TempDir, Arc<crate::session::Session>) {
    let tmp = tempfile::tempdir().unwrap();
    let core = build_test_core_with(
        pled_harness_store::Store::open_in_memory().unwrap(),
        &tmp,
        Arc::new(streams),
        |cfg| {
            cfg.context.keep_recent_messages = 2;
            cfg.context.compaction_model = Some("mock/mock-model".into());
        },
    )
    .await;
    let id = core
        .open_session(Attach::New {
            cwd: tmp.path().to_path_buf(),
            model: Some(ModelRoute::new("mock", "mock-model")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    for (seq, text) in [(1, "goal"), (4, "constraint"), (5, "keep"), (6, "tail")] {
        agent.history.lock().unwrap().next_seq = seq;
        // Big enough that a summary can beat the span it replaces.
        crate::turn::persist_history_message(
            &session,
            &agent,
            Message::user(format!("{text} {}", "x".repeat(1_500))),
        )
        .await
        .unwrap();
    }
    (tmp, session)
}

#[tokio::test]
async fn rejected_hot_summary_is_billed_and_the_transcript_recovers_the_fold_boundary() {
    for hot in [
        ("## Goal & user constraints", StopReason::MaxTokens),
        (SUMMARY, StopReason::MaxTokens),
        (
            "## Goal & user constraints\n- incomplete",
            StopReason::EndTurn,
        ),
    ] {
        let (_tmp, session) = session_with_streams(SummaryStreams {
            hot,
            transcript: (SUMMARY, StopReason::EndTurn),
        })
        .await;
        let agent = session.main_agent().unwrap();
        let route = agent.info().model;
        let prefix = CompletionRequest {
            model: route.model.clone(),
            ..Default::default()
        };
        let out = compaction::compact_idle(&session, &agent, 100, &prefix, &route, None)
            .await
            .unwrap();
        assert!(out.changed);
        assert_eq!(out.summary_requests, 2);
        let (totals, requests) = session
            .store
            .usage_with_requests(&session.id)
            .await
            .unwrap();
        assert_eq!((totals.input, totals.output, requests), (150, 14, 2));
        let recovered = crate::core::open::load_subagent_history(
            &session.store,
            &session.id,
            &agent.id(),
            None,
            128,
        )
        .await
        .unwrap();
        assert_eq!(recovered.summary_upto, 4);
        assert_eq!(recovered.message_seqs, [5, 6]);
        assert!(recovered.summary.unwrap().starts_with(SUMMARY));
    }
}

#[tokio::test]
async fn unusable_transcript_is_paid_but_optional_compaction_preserves_history() {
    for transcript in [
        ("I cannot comply", StopReason::ContentFilter),
        (SUMMARY, StopReason::ContentFilter),
        ("I cannot comply", StopReason::EndTurn),
        (
            "## Goal & user constraints\n- incomplete",
            StopReason::EndTurn,
        ),
    ] {
        let (_tmp, session) = session_with_streams(SummaryStreams {
            hot: ("no", StopReason::EndTurn),
            transcript,
        })
        .await;
        let agent = session.main_agent().unwrap();
        let route = agent.info().model;
        let prefix = CompletionRequest {
            model: route.model.clone(),
            ..Default::default()
        };
        let before = agent.history.lock().unwrap().rows();
        let out = compaction::compact_idle(&session, &agent, 100, &prefix, &route, None)
            .await
            .unwrap();
        assert!(!out.changed);
        assert_eq!(out.summary_requests, 2);
        let usage = session.snapshot().usage;
        assert_eq!((usage.input, usage.output, usage.turns), (150, 14, 0));
        assert_eq!(agent.history.lock().unwrap().rows(), before);
        assert_eq!(agent.compaction_generation(), 0);
        let cached = Some(Cached {
            prefix: &prefix,
            route: &route,
        });
        let preview = compaction::preview(
            &session,
            &route,
            &before,
            None,
            0,
            compaction::Density(1.0),
            0.8,
        );
        let quote = compaction::select(&session, &agent, &preview, false, &route, true, 100);
        let priced = compaction::compact_priced(&session, &agent, 100, cached, 0.8, &quote, None)
            .await
            .unwrap();
        assert_eq!((priced.changed, priced.summary_requests), (false, 2));
        assert_eq!(agent.history.lock().unwrap().rows(), before);
        let saved = session
            .store
            .load_compaction(&session.id, &agent.id())
            .await;
        assert_eq!(saved.unwrap(), None);

        // The same failure at the hard ceiling takes the existing local digest path.
        let out = compaction::compact_decided(&session, &agent, 26_000, cached, false, 0.8, None)
            .await
            .unwrap();
        assert!(out.changed);
        let history = agent.history.lock().unwrap();
        assert!(
            history
                .summary
                .as_deref()
                .unwrap()
                .contains("Automatic digest")
        );
        // 26,000 tokens against a 25,600 ceiling: the kept messages halve (two, then
        // one) until the digest and the tail leave room under it.
        assert_eq!(history.summary_upto, 5);
        assert_eq!(history.message_seqs, [6]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn after_step_compaction_aborts_immediately_on_cancel() {
    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.context.economy.enabled = false;
        cfg.context.compaction_threshold = Some(0.5);
        cfg.context.keep_recent_messages = 2;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let mut request = CompletionRequest {
        model: route.model.clone(),
        ..Default::default()
    };
    {
        let mut history = agent.history.lock().unwrap();
        for i in 0..8 {
            history.push(Message::user(format!("old {i} {}", "x".repeat(12_000))));
        }
        request.messages = history.for_request();
    }
    economy::note_request(&agent, &route, &request);
    let usage = Usage {
        input_tokens: u64::from(request.estimate_input_tokens()),
        ..Usage::default()
    };
    agent.note_request_usage(&usage);
    economy::note_usage(&agent, &usage);
    mock.push(MockResponse::Slow {
        text: SUMMARY.into(),
        delay: std::time::Duration::from_secs(30),
    });

    let cancel = tokio_util::sync::CancellationToken::new();
    let handle = tokio::spawn({
        let session = session.clone();
        let agent = agent.clone();
        let route = route.clone();
        let cancel = cancel.clone();
        async move {
            economy::after_step(&session, &agent, &route, &cancel).await;
        }
    });

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while mock.requests().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("summary request started");

    let started = std::time::Instant::now();
    cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(1), handle)
        .await
        .expect("after_step must abort promptly on cancel")
        .expect("task join ok");
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    assert_eq!(agent.compaction_generation(), 0);
    assert!(agent.history.lock().unwrap().summary.is_none());
}

struct CountingFailingProvider {
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl Provider for CountingFailingProvider {
    fn id(&self) -> &str {
        "mock"
    }

    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let events = [
            StreamEvent::TextDelta {
                text: "functions.bash:0{}".into(),
            },
            StreamEvent::MessageEnd {
                stop: StopReason::ToolUse,
            },
        ];
        Ok(Box::pin(futures::stream::iter(events.into_iter().map(Ok))))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![self.model_info("mock-model")])
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        MockProvider::new(self.id()).model_info(model)
    }
}

#[tokio::test]
async fn failed_optional_compaction_enters_cooldown() {
    let provider = Arc::new(CountingFailingProvider {
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let tmp = tempfile::tempdir().unwrap();
    let core = build_test_core_with(
        pled_harness_store::Store::open_in_memory().unwrap(),
        &tmp,
        provider.clone(),
        |cfg| {
            cfg.context.economy.enabled = true;
            cfg.context.economy.time_weight = 0.0;
            cfg.context.compaction_threshold = Some(0.95);
            cfg.context.keep_recent_messages = 2;
            cfg.context.keep_recent_turns = 1;
            cfg.context.compaction_model = Some("mock/mock-model".into());
            cfg.pricing.insert(
                "mock-model".into(),
                pled_harness_types::Pricing {
                    input_per_m: 10.0,
                    output_per_m: 1.0,
                    cache_read_per_m: Some(10.0),
                    cache_write_per_m: Some(10.0),
                    ..Default::default()
                },
            );
        },
    )
    .await;
    let route = ModelRoute::new("mock", "mock-model");
    let id = core
        .open_session(Attach::New {
            cwd: tmp.path().to_path_buf(),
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
    let agent = session.main_agent().unwrap();
    let mut request = CompletionRequest {
        model: route.model.clone(),
        ..Default::default()
    };
    {
        let mut history = agent.history.lock().unwrap();
        for i in 0..10 {
            history.push(Message::user(format!("old {i} {}", "x".repeat(8_000))));
        }
        request.messages = history.for_request();
    }
    economy::note_request(&agent, &route, &request);
    let usage = Usage {
        input_tokens: u64::from(request.estimate_input_tokens()),
        ..Usage::default()
    };
    agent.note_request_usage(&usage);
    economy::note_usage(&agent, &usage);
    crate::turn::system::frozen_prompt(&session, &agent, tmp.path()).await;
    {
        let mut state = agent.economy.lock(0);
        state.growth = 0;
        state.phase = economy::Phase::Requested;
        state.remaining = Some((100, state.requests));
    }

    let cancel = tokio_util::sync::CancellationToken::new();
    economy::after_step(&session, &agent, &route, &cancel).await;
    let first_calls = provider.calls.load(std::sync::atomic::Ordering::SeqCst);
    assert!(first_calls >= 1, "first optional compaction must run");
    let (requests, cooldown_until) = {
        let state = agent.economy.lock(agent.compaction_generation());
        (state.requests, state.compact_cooldown_until)
    };
    assert!(
        cooldown_until > requests,
        "failed optional compaction must arm cooldown: requests={requests} cooldown_until={cooldown_until}"
    );

    economy::after_step(&session, &agent, &route, &cancel).await;
    assert_eq!(
        provider.calls.load(std::sync::atomic::Ordering::SeqCst),
        first_calls,
        "cooldown must suppress repeated optional compaction summary calls"
    );
}

#[tokio::test]
async fn request_compact_rejects_when_turn_lock_held_and_honors_cancel() {
    let provider = Arc::new(CountingFailingProvider {
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let tmp = tempfile::tempdir().unwrap();
    let core = build_test_core_with(
        pled_harness_store::Store::open_in_memory().unwrap(),
        &tmp,
        provider,
        |_| {},
    )
    .await;
    let id = core
        .open_session(Attach::New {
            cwd: tmp.path().to_path_buf(),
            model: Some(ModelRoute::new("mock", "mock-model")),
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

    // Holding turn_lock must cause Request::Compact to reject immediately instead of blocking.
    let guard = main.turn_lock.try_lock().unwrap();
    let reply = core.handle(&id, pled_harness_types::Request::Compact).await;
    assert!(matches!(reply, pled_harness_types::Reply::Error { .. }));
    drop(guard);

    // Pre-cancelled manual compaction returns Cancelled promptly without mutating history.
    let cancel = tokio_util::sync::CancellationToken::new();
    cancel.cancel();
    let err = crate::compaction::compact_cancellable(&session, &main, Some(&cancel))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        crate::CoreError::Provider(pled_harness_provider::ProviderError::Cancelled)
    ));
}
