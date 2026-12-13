//! The whole request path: refusal, transcript summary, then a rebuilt model request.

use std::time::Duration;

use pled_harness_provider::mock::MockResponse;
use pled_harness_types::{AgentId, Event, Message, StreamEvent, TranscriptKind, TurnStop, Usage};

use crate::compaction::compaction_tests::SUMMARY;
use crate::session::Session;
use crate::session::session_tests::setup_test_session_with;

const LIMIT: &str =
    "This model's maximum context length is 16384 tokens. However, you requested 20000 tokens.";

type Events = tokio::sync::broadcast::Receiver<(u64, Event)>;

async fn history(session: &Session) {
    let main = session.main_agent().unwrap();
    for i in 0..8 {
        let message = Message::user(format!("old {i} {}", "x".repeat(1500)));
        super::persist_history_message(session, &main, message)
            .await
            .unwrap();
    }
}

async fn end(rx: &mut Events, id: &AgentId) -> (TurnStop, Vec<Event>) {
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            match rx.recv().await.unwrap().1 {
                Event::TurnEnded { agent, stop, .. } if &agent == id => return (stop, events),
                event => events.push(event),
            }
        }
    })
    .await
    .expect("turn ended")
}

#[tokio::test]
async fn rejected_request_is_compacted_once_and_rebuilt_with_the_current_state() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    history(&session).await;
    let main = session.main_agent().unwrap();
    session.usage.write().unwrap().context_tokens = 30_000;
    let mut rx = session.events.subscribe();
    mock.push(MockResponse::ContextLength(LIMIT.into()));
    mock.push(MockResponse::Text(SUMMARY.into()));
    mock.push(MockResponse::Text("done".into()));
    session
        .submit_user_message("current task".into())
        .await
        .unwrap();
    let (stop, events) = end(&mut rx, &main.id()).await;
    assert_eq!(stop, TurnStop::Completed);
    let requests = mock.requests();
    assert_eq!(requests.len(), 3);
    let (original, summary, retry) = (&requests[0], &requests[1], &requests[2]);
    assert!(summary.messages[0].text().contains("old 0"));
    assert!(summary.tools.is_empty(), "no hot summary of rejected input");
    assert!(retry.estimate_input_tokens() < original.estimate_input_tokens());
    let texts: Vec<_> = retry.messages.iter().map(|m| m.text()).collect();
    assert!(texts.iter().any(|t| t.contains(SUMMARY)));
    assert_eq!(texts.iter().filter(|t| *t == "current task").count(), 1);
    let updates = texts.iter().filter(|t| t.starts_with("<state_update>"));
    assert_eq!(updates.count(), 1);
    assert_eq!(main.compaction_generation(), 1);
    let (saved, _) = session
        .store
        .load_compaction(&id, &main.id())
        .await
        .unwrap()
        .unwrap();
    assert!(saved.contains(SUMMARY));
    assert!(events.iter().any(|event| {
        matches!(event, Event::UsageUpdated(u) if u.input == 100 && (1..30_000).contains(&u.context_tokens))
    }));
    let totals = session.snapshot().usage;
    assert_eq!((totals.input, totals.output, totals.turns), (200, 40, 1));
    assert_eq!(totals.context_tokens, 120, "retry supersedes the estimate");
    assert_eq!(totals.context_window, Some(16_384));
    assert_eq!(
        crate::compaction::context_window(&session, &main.info().model),
        16_384
    );
}

#[tokio::test]
async fn second_overflow_stops_even_when_it_arrives_in_the_stream() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    history(&session).await;
    let main = session.main_agent().unwrap();
    main.note_request_usage(&Usage {
        input_tokens: 15_000,
        ..Usage::default()
    });
    let mut rx = session.events.subscribe();
    mock.push(MockResponse::ContextLength(LIMIT.into()));
    mock.push(MockResponse::Text(SUMMARY.into()));
    mock.push(MockResponse::StreamContextLength {
        before: vec![StreamEvent::MessageStart { model: None }],
        message: "still too long".into(),
    });
    session.submit_user_message("go".into()).await.unwrap();
    let (stop, _) = end(&mut rx, &AgentId::main()).await;
    assert!(
        matches!(stop, TurnStop::Failed { message } if message.contains("context length exceeded: still too long"))
    );
    assert_eq!(mock.requests().len(), 3);
    assert_eq!(main.compaction_generation(), 1);
    assert_eq!(main.observed_prompt_tokens(), None);
    assert!(session.snapshot().usage.context_tokens < 15_000);
}

#[tokio::test]
async fn an_overflowing_summary_does_not_replace_history_with_a_digest_or_retry() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    history(&session).await;
    let mut rx = session.events.subscribe();
    mock.push(MockResponse::ContextLength(LIMIT.into()));
    mock.push(MockResponse::ContextLength("summary too long".into()));
    session.submit_user_message("go".into()).await.unwrap();
    let (stop, _) = end(&mut rx, &AgentId::main()).await;
    assert!(
        matches!(stop, TurnStop::Failed { message } if message.contains("context length exceeded"))
    );
    assert_eq!(mock.requests().len(), 2);
    assert_eq!(session.main_agent().unwrap().compaction_generation(), 0);
    let saved = session.store.load_compaction(&id, &AgentId::main()).await;
    assert_eq!(saved.unwrap(), None);
}

#[tokio::test]
async fn a_lone_user_request_cannot_be_compacted() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let mut rx = session.events.subscribe();
    mock.push(MockResponse::ContextLength(
        "prompt is too long: 18000 tokens > 16000 maximum".into(),
    ));
    session
        .submit_user_message("only request".into())
        .await
        .unwrap();
    let (stop, _) = end(&mut rx, &AgentId::main()).await;
    assert!(
        matches!(stop, TurnStop::Failed { message } if message.contains("context length exceeded"))
    );
    assert_eq!(mock.requests().len(), 1);
    assert_eq!(session.snapshot().usage.context_window, Some(16_000));
}

#[tokio::test]
async fn a_refusal_below_the_catalog_window_lowers_the_next_proactive_ceiling() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let route = session.main_agent().unwrap().info().model;
    let before = crate::economy::ceiling(&session, &route).tokens;
    let mut rx = session.events.subscribe();
    mock.push(MockResponse::ContextLength(
        "Input exceeds the context window".into(),
    ));
    session
        .submit_user_message("x".repeat(32_000))
        .await
        .unwrap();
    let (stop, _) = end(&mut rx, &AgentId::main()).await;
    assert!(matches!(stop, TurnStop::Failed { .. }));
    let sent = mock.requests();
    assert_eq!(sent.len(), 1, "do not summarize the sole user request");
    assert_eq!(
        session.snapshot().usage.context_window,
        Some(sent[0].estimate_input_tokens())
    );
    assert!(crate::economy::ceiling(&session, &route).tokens < before);
}

#[tokio::test]
async fn reasoning_and_tool_output_also_prevent_replay() {
    for output in [
        StreamEvent::ReasoningDelta {
            text: "thinking".into(),
        },
        StreamEvent::ReasoningSignature {
            signature: "signed".into(),
            kind: None,
        },
        StreamEvent::ToolCallStart {
            index: 0,
            id: pled_harness_types::CallId::new("one"),
            name: "write".into(),
        },
    ] {
        let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
        let session = core.session(&id).unwrap();
        history(&session).await;
        let mut rx = session.events.subscribe();
        mock.push(MockResponse::StreamContextLength {
            before: vec![output],
            message: LIMIT.into(),
        });
        session.submit_user_message("go".into()).await.unwrap();
        let (stop, _) = end(&mut rx, &AgentId::main()).await;
        assert!(matches!(stop, TurnStop::Failed { .. }));
        assert_eq!(mock.requests().len(), 1);
    }
}

#[tokio::test]
async fn partial_output_is_flushed_once_and_never_replayed() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    history(&session).await;
    let mut rx = session.events.subscribe();
    mock.push(MockResponse::StreamContextLength {
        before: vec![
            StreamEvent::TextDelta {
                text: "partial ".into(),
            },
            StreamEvent::TextDelta {
                text: "answer".into(),
            },
        ],
        message: LIMIT.into(),
    });
    session.submit_user_message("go".into()).await.unwrap();
    let (stop, events) = end(&mut rx, &AgentId::main()).await;
    assert!(matches!(stop, TurnStop::Failed { .. }));
    assert_eq!(mock.requests().len(), 1);
    let mut deltas = String::new();
    for event in events {
        if let Event::TextDelta { text, .. } = event {
            deltas.push_str(&text);
        }
    }
    assert_eq!(deltas, "partial answer");
    let mut answers = Vec::new();
    for item in session.snapshot().transcript {
        if let TranscriptKind::Assistant {
            text,
            complete: true,
        } = item.kind
        {
            answers.push(text);
        }
    }
    assert_eq!(answers, ["partial answer"]);
    let saved = session.store.load_messages(&id, &AgentId::main()).await;
    let saved = saved.unwrap();
    assert_eq!(saved.last().unwrap().message.text(), "partial answer");
}

#[tokio::test]
async fn subagent_stream_refusal_compacts_only_its_fork_and_keeps_usage() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    history(&session).await;
    let mut rx = session.events.subscribe();
    mock.push(MockResponse::StreamContextLength {
        before: vec![
            StreamEvent::MessageStart { model: None },
            StreamEvent::Usage(Usage {
                input_tokens: 7,
                ..Usage::default()
            }),
        ],
        message: LIMIT.into(),
    });
    mock.push(MockResponse::Text(SUMMARY.into()));
    mock.push(MockResponse::Text("child answer".into()));
    mock.push(MockResponse::Text("parent notified".into()));
    let child = session
        .spawn_agent(pled_harness_tools::AgentSpec {
            name: Some("fork".into()),
            prompt: "child task".into(),
            tools: None,
            exclude_tools: None,
            fork: true,
            model: None,
            effort: None,
        })
        .await
        .unwrap();
    let (stop, events) = end(&mut rx, &child).await;
    assert_eq!(stop, TurnStop::Completed);
    assert!(events.iter().any(
        |event| matches!(event, Event::UsageUpdated(u) if u.input == 207 && u.context_tokens == 0)
    ));
    let saved = session.store.load_compaction(&id, &child).await.unwrap();
    assert!(saved.is_some());
    assert_eq!(session.main_agent().unwrap().compaction_generation(), 0);
    let requests = mock.requests();
    let retry = &requests[2];
    let mut texts = retry.messages.iter().map(|m| m.text());
    assert!(texts.any(|t| t.contains(SUMMARY)));
    assert_eq!(requests[0].cache_key, retry.cache_key);
}
