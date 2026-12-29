//! What happens around one model step: usage published as it accrues, the
//! compaction check after the final step, the summary asked of the cached prompt,
//! and a response cut at the output limit.

use std::sync::Arc;
use std::time::Duration;

use pled_harness_provider::EventStream;
use pled_harness_provider::mock::MockResponse;
use pled_harness_types::{CallId, Event, Role, StopReason, StreamEvent};
use tokio_util::sync::CancellationToken;

use crate::compaction::compaction_tests::SUMMARY;
use crate::session::Session;
use crate::session::session_tests::setup_test_session_with;
use crate::turn::stream::{CUT_OFF_PREFIX, consume_stream};

type Events = tokio::sync::broadcast::Receiver<(u64, Event)>;

async fn wait_turn_end(rx: &mut Events) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok((_, Event::TurnEnded { agent, .. })) = rx.recv().await
                && agent.is_main()
            {
                return;
            }
        }
    })
    .await
    .expect("the turn ends");
}

async fn turn(session: &Arc<Session>, rx: &mut Events, text: &str) {
    session.submit_user_message(text.into()).await.unwrap();
    wait_turn_end(rx).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reasoning_replay_is_bound_to_the_route_that_served_the_answer() {
    use pled_harness_provider::OpenAiCompat;
    use pled_harness_types::{ModelRoute, ProviderConfig};

    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    session
        .set_model(ModelRoute::new("mock", "kimi-k3"))
        .await
        .unwrap();
    mock.push(MockResponse::ReasoningThenText {
        reasoning: "first plan".into(),
        text: "done".into(),
    });
    turn(&session, &mut rx, "one").await;
    let history = session
        .store
        .load_messages(&id, &pled_harness_types::AgentId::main())
        .await
        .unwrap();
    let mut request = pled_harness_provider::CompletionRequest {
        model: "kimi-k3".into(),
        messages: history
            .into_iter()
            .map(|row| Arc::new(row.message))
            .collect(),
        ..Default::default()
    };
    request
        .messages
        .push(Arc::new(pled_harness_types::Message::user("next")));
    for (provider, expected) in [("mock", true), ("other", false)] {
        let adapter = OpenAiCompat::new(
            provider,
            ProviderConfig {
                base_url: "https://api.moonshot.ai/v1".into(),
                ..Default::default()
            },
            Default::default(),
            None,
            Default::default(),
        )
        .unwrap();
        let body = adapter.build_body(&request);
        let answer = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["content"] == "done")
            .unwrap();
        assert_eq!(answer["reasoning_content"] == "first plan", expected);
    }
}

#[tokio::test]
async fn cancellation_before_dispatch_preserves_the_previous_sent_prefix() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let cancel = CancellationToken::new();
    cancel.cancel();
    let attempt = super::request::Recovery::default()
        .send(
            &session,
            &agent,
            &cancel,
            mock.as_ref(),
            &route,
            pled_harness_provider::CompletionRequest {
                system_static: "never sent".into(),
                ..Default::default()
            },
        )
        .await;
    assert!(matches!(attempt, super::request::Attempt::Interrupted));
    assert!(
        agent
            .economy
            .lock(agent.compaction_generation())
            .last
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_is_published_after_every_step_not_only_at_the_turns_end() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    let gate = Arc::new(tokio::sync::Semaphore::new(0));

    // Step 1 calls a tool that does not exist (an error result, the turn goes on);
    // step 2 parks half way through its answer.
    mock.push(MockResponse::ToolCalls {
        text: None,
        calls: vec![("nope".into(), serde_json::json!({}))],
    });
    mock.push(MockResponse::Gated {
        text: "the answer".into(),
        gate: gate.clone(),
    });
    session.submit_user_message("go".into()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok((_, Event::TextDelta { agent, .. })) = rx.recv().await
                && agent.is_main()
            {
                return;
            }
        }
    })
    .await
    .expect("step 2 starts answering");

    // Mid-turn: step 1 is in the totals, the gauge and the card.
    assert!(agent.is_running());
    let mid = session.usage.read().unwrap().clone();
    assert_eq!(mid.input, 100, "step 1's prompt");
    assert_eq!(mid.output, 20);
    assert_eq!(
        mid.context_tokens, 120,
        "prompt plus reply, where the next step starts"
    );
    assert_eq!(mid.context_window, Some(32_000));
    assert_eq!(agent.info().tokens_in, 100);
    assert_eq!(mid.turns, 0, "the turn is not over");

    gate.add_permits(1);
    wait_turn_end(&mut rx).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    // Settled once: the turn's end adds only what the steps had not.
    let done = session.usage.read().unwrap().clone();
    assert_eq!(done.input, 200, "two steps, counted once each");
    assert_eq!(done.output, 40);
    assert_eq!(done.turns, 1);
    assert_eq!(agent.info().tokens_in, 200);
    let samples = session
        .store
        .economy_samples(&session.meta().cwd.to_string_lossy(), 20)
        .await
        .unwrap();
    assert_eq!(samples.requests_per_turn["mock/mock-model"], [2]);
}

/// ~400 tokens: an automatic compaction only pays for a summary of a span bigger than
/// the smallest valid one (256 tokens), so what the tests fold has to be that big.
fn big(word: &str) -> String {
    format!("{word} ").repeat(800)
}

/// The first turn's reply reports 1_000 prompt tokens for a 539-token estimate (517 of it
/// the system prompt): under the ceiling below, and the density the next turn's size is
/// judged by.
fn under_the_ceiling(mock: &pled_harness_provider::mock::MockProvider) {
    mock.set_usage(pled_harness_types::Usage {
        input_tokens: 1_000,
        output_tokens: 20,
        ..Default::default()
    });
}

/// Every later reply reports a prompt over the ceiling below (2_720 tokens). A fold only
/// counts when it can get the prompt under it: with the system prompt and the one kept
/// message that is ~2_200 at the first turn's density and ~2_300 at this one's.
fn over_the_ceiling(mock: &pled_harness_provider::mock::MockProvider) {
    mock.set_usage(pled_harness_types::Usage {
        input_tokens: 3_000,
        output_tokens: 20,
        ..Default::default()
    });
}

/// A ceiling the first turn stays under and the later replies cross, and three kept
/// messages so the second turn has something to fold.
fn eager_compaction(config: &mut pled_harness_types::Config) {
    config.context.compaction_threshold = Some(0.080);
    // The first turn's user message, its environment update and the answer.
    config.context.keep_recent_messages = 3;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_final_step_without_tool_calls_is_checked_for_compaction_too() {
    let (core, mock, _tmp, id) = setup_test_session_with(eager_compaction).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let mut rx = core.subscribe(&id).unwrap();

    under_the_ceiling(&mock);
    mock.push(MockResponse::Text(big("one")));
    turn(&session, &mut rx, "a").await;
    over_the_ceiling(&mock);
    assert!(
        agent.history.lock().unwrap().summary.is_none(),
        "the first turn is under the ceiling"
    );

    // Turn b: the new input crosses the ceiling before the first request (a summary
    // then), and the answer crosses it again after the final step (a second summary).
    mock.push(MockResponse::Text(SUMMARY.into()));
    mock.push(MockResponse::Text("two".into()));
    mock.push(MockResponse::Text(SUMMARY.into()));
    turn(&session, &mut rx, &big("b")).await;
    assert_eq!(mock.requests().len(), 4, "one, summary, two, summary");

    // Every step of this turn answered in plain text: no tool call, one step. The
    // old loop never reached its check after such a step.
    let history = agent.history.lock().unwrap();
    assert!(
        history
            .summary
            .as_deref()
            .is_some_and(|s| s.contains("keep going")),
        "the final step must trigger the compaction: {:?}",
        history.summary
    );
    assert!(agent.compaction_generation() >= 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_automatic_summary_is_asked_of_the_cached_prompt() {
    let (core, mock, _tmp, id) = setup_test_session_with(eager_compaction).await;
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();

    under_the_ceiling(&mock);
    mock.push(MockResponse::Text(big("one")));
    turn(&session, &mut rx, "a").await;
    over_the_ceiling(&mock);
    mock.push(MockResponse::Text(SUMMARY.into()));
    mock.push(MockResponse::Text("two".into()));
    mock.push(MockResponse::Text(SUMMARY.into()));
    turn(&session, &mut rx, &big("b")).await;

    let reqs = mock.requests();
    assert_eq!(
        reqs.len(),
        4,
        "the ceiling before turn b and after its step"
    );
    // Before turn b: asked of turn one's prompt, the new input after it.
    let (turn_one, early) = (&reqs[0], &reqs[1]);
    assert_eq!(early.system_dynamic, turn_one.system_dynamic);
    assert_eq!(
        early.messages[..turn_one.messages.len()],
        turn_one.messages[..]
    );
    let (turn_two, summary) = (&reqs[2], &reqs[3]);
    // Every summary call is paid for, once: the first turn's 1_000 in and three requests of
    // the later 3_000, 20 out each.
    let usage = session.usage.read().unwrap().clone();
    assert_eq!((usage.input, usage.output), (10_000, 80));
    assert_eq!(usage.turns, 2, "the summaries are not turns");
    // The summary request is the last turn request: same system prompt, same tools,
    // the same messages (a cache read), then the answer it produced, then the ask.
    assert_eq!(summary.system_static, turn_two.system_static);
    assert_eq!(summary.system_dynamic, turn_two.system_dynamic);
    assert_eq!(summary.tools.len(), turn_two.tools.len());
    assert_eq!(summary.cache_key, turn_two.cache_key);
    // What reaches the wire (the summary message is rendered per request, its local
    // timestamp differs).
    for (a, b) in turn_two.messages.iter().zip(&summary.messages) {
        assert_eq!(
            (a.role, &a.content),
            (b.role, &b.content),
            "the cached history is re-sent untouched"
        );
    }
    assert_eq!(summary.messages.len(), turn_two.messages.len() + 2);
    assert_eq!(summary.messages.last().unwrap().role, Role::User);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_summary_for_another_model_keeps_the_rendered_transcript() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        eager_compaction(config);
        config.context.compaction_model = Some("mock/summary-model".into());
    })
    .await;
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();

    under_the_ceiling(&mock);
    mock.push(MockResponse::Text(big("one")));
    turn(&session, &mut rx, "a").await;
    over_the_ceiling(&mock);
    mock.push(MockResponse::Text(SUMMARY.into()));
    mock.push(MockResponse::Text("two".into()));
    mock.push(MockResponse::Text(SUMMARY.into()));
    turn(&session, &mut rx, &big("b")).await;

    let reqs = mock.requests();
    let summary = reqs.last().unwrap();
    assert_eq!(summary.model, "summary-model");
    assert_eq!(summary.messages.len(), 1, "one rendered user message");
    assert!(summary.messages[0].text().contains("<conversation>"));
}

fn call_events(
    index: u32,
    id: &str,
    args: &str,
) -> Vec<Result<StreamEvent, pled_harness_provider::ProviderError>> {
    vec![
        Ok(StreamEvent::ToolCallStart {
            index,
            id: CallId::new(id),
            name: "write".into(),
        }),
        Ok(StreamEvent::ToolCallArgsDelta {
            index,
            delta: args.into(),
        }),
    ]
}

async fn consume(
    session: &Arc<Session>,
    mut events: Vec<Result<StreamEvent, pled_harness_provider::ProviderError>>,
    stop: StopReason,
) -> crate::turn::stream::StreamOutcome {
    events.push(Ok(StreamEvent::MessageEnd { stop }));
    let stream: EventStream = Box::pin(futures::stream::iter(events));
    let agent = session.main_agent().unwrap();
    consume_stream(
        session,
        &agent,
        &CancellationToken::new(),
        stream,
        &mut None,
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_output_limit_tears_only_the_call_that_was_streaming() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let mut events = call_events(0, "c0", r#"{"path":"a.txt","content":"complete"}"#);
    // A gateway closed this one's string and object itself: valid JSON, torn file.
    events.extend(call_events(
        1,
        "c1",
        r#"{"path":"b.txt","content":"half of a fi Malformed"}"#,
    ));

    let out = consume(&session, events, StopReason::MaxTokens).await;

    assert_eq!(out.tool_calls.len(), 2);
    assert!(
        out.tool_calls[0].parse_err.is_none(),
        "closed by the next call starting"
    );
    assert_eq!(out.tool_calls[0].input["path"], "a.txt");
    let torn = &out.tool_calls[1];
    assert!(
        torn.parse_err
            .as_deref()
            .unwrap()
            .starts_with(CUT_OFF_PREFIX)
    );
    assert_eq!(
        torn.input,
        serde_json::json!({}),
        "the torn content never reaches a tool"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_normal_end_runs_every_call() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let events = call_events(0, "c0", r#"{"path":"a.txt","content":"x"}"#);

    let out = consume(&session, events, StopReason::ToolUse).await;

    assert!(out.tool_calls[0].parse_err.is_none());
    assert_eq!(out.tool_calls[0].input["content"], "x");
}

/// The main agent's rail status follows what the native stream carries: `thinking`
/// for reasoning, `writing` for prose, `preparing <tool>` for a call, one
/// `AgentUpdated` per change and none per delta. A label left over from the previous
/// step's tool (`agent spawn`) does not outlive the first delta.
#[tokio::test(flavor = "multi_thread")]
async fn native_stream_activity_follows_the_stream() {
    use pled_harness_types::AgentStatus;

    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    agent.set_status(AgentStatus::RunningTool, Some("agent spawn".to_string()));
    let mut rx = core.subscribe(&id).unwrap();

    let text = |s: &str| Ok(StreamEvent::TextDelta { text: s.into() });
    let mut events = vec![
        Ok(StreamEvent::ReasoningDelta { text: "hm".into() }),
        Ok(StreamEvent::ReasoningDelta { text: "m".into() }),
        text("Working "),
        text("on "),
        text("it"),
    ];
    events.extend(call_events(0, "c0", r#"{"path":"a.txt","content":"x"}"#));
    consume(&session, events, StopReason::ToolUse).await;

    let mut seen = Vec::new();
    while let Ok((_, event)) = rx.try_recv() {
        if let Event::AgentUpdated(info) = event
            && info.id.is_main()
        {
            seen.push(info.activity.unwrap_or_default());
        }
    }
    assert_eq!(seen, ["thinking", "writing", "preparing write"]);
    assert_eq!(agent.info().status, AgentStatus::Thinking);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_that_just_stops_mid_arguments_is_reported_as_cut() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    // The connection ended without a finish reason (the provider layer then
    // invents one): the arguments simply stop.
    let events = call_events(0, "c0", r#"{"path":"a.txt","content":"half of a fi"#);

    let out = consume(&session, events, StopReason::ToolUse).await;

    assert!(
        out.tool_calls[0]
            .parse_err
            .as_deref()
            .unwrap()
            .starts_with(CUT_OFF_PREFIX)
    );
}

fn register_bash(session: &Arc<Session>, agent: &Arc<crate::agent::Agent>) {
    let tool = Arc::new(pled_harness_tools::builtin::bash::BashTool::default());
    session.tools.write().unwrap().register(tool.clone());
    agent.tools.write().unwrap().register(tool);
}

fn echo_call(cmd: &str) -> MockResponse {
    MockResponse::ToolCalls {
        text: None,
        calls: vec![("bash".into(), serde_json::json!({"command": cmd}))],
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn echo_fillers_with_running_task_force_sleep_after_two_refusals() {
    let (core, mock, temp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    register_bash(&session, &agent);
    let mut rx = core.subscribe(&id).unwrap();

    let mut spec = pled_harness_exec::TaskSpec::new(
        session.id.clone(),
        agent.id(),
        "sleep 300",
        temp.path().to_path_buf(),
    );
    spec.background = true;
    let task = session.tasks.spawn(spec).await.unwrap();
    assert!(session.has_running_tasks_for(&agent.id()));

    mock.push(echo_call("echo waittestprov"));
    mock.push(echo_call("echo w"));
    mock.push(echo_call("echo w2"));

    turn(&session, &mut rx, "wait for build").await;

    assert_eq!(mock.requests().len(), 2, "echo w2 must never be sent");
    let _ = session.tasks.kill(&task.id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn echo_fillers_with_live_subagent_force_sleep_after_two_refusals() {
    let (core, mock, _temp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    register_bash(&session, &main);
    let mut rx = core.subscribe(&id).unwrap();

    let sub_id = pled_harness_types::AgentId::new("agt-live-helper");
    let sub = Arc::new(crate::agent::Agent::new(
        sub_id.clone(),
        pled_harness_types::AgentInfo {
            id: sub_id.clone(),
            name: "helper".into(),
            kind: pled_harness_types::AgentKind::Sub,
            status: pled_harness_types::AgentStatus::Thinking,
            activity: None,
            started_at_ms: pled_harness_types::now_ms(),
            finished_at_ms: None,
            tokens_in: 0,
            tokens_out: 0,
            model: main.info().model,
            effort: pled_harness_types::Effort::Medium,
            parent: Some(main.id()),
            summary: None,
            error: None,
        },
        crate::agent::History::default(),
        pled_harness_tools::ToolRegistry::new(),
        200,
        Some("work".into()),
    ));
    session.agents.write().unwrap().insert(sub_id, sub);
    assert!(!session.has_running_tasks_for(&main.id()));
    assert!(session.has_wake_source_for(&main));

    mock.push(echo_call("echo w"));
    mock.push(echo_call("echo w2"));
    mock.push(echo_call("echo w3"));

    turn(&session, &mut rx, "wait for helper").await;

    assert_eq!(mock.requests().len(), 2, "echo w3 must never be sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_echo_spin_stops_with_warning_notice() {
    let (core, mock, _temp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    register_bash(&session, &agent);
    let mut rx = core.subscribe(&id).unwrap();

    for idx in 1..=5 {
        mock.push(echo_call(&format!("echo w{idx}")));
    }

    turn(&session, &mut rx, "do something").await;

    assert_eq!(
        mock.requests().len(),
        4,
        "step 1 runs, steps 2..4 refused, step 5 never sent"
    );
    let warned = agent.transcript.lock().unwrap().tail.iter().any(|item| {
        matches!(
            &item.kind,
            pled_harness_types::TranscriptKind::Notice {
                level: pled_harness_types::ToastLevel::Warn,
                text,
            } if text.contains("repeated no-op or identical tool calls")
        )
    });
    assert!(warned, "expected a warning notice for the spin stop");
}

struct GatedDeltaProvider {
    gate: Arc<tokio::sync::Notify>,
}

#[async_trait::async_trait]
impl pled_harness_provider::Provider for GatedDeltaProvider {
    fn id(&self) -> &str {
        "mock"
    }

    async fn complete(
        &self,
        _req: pled_harness_provider::CompletionRequest,
    ) -> Result<EventStream, pled_harness_provider::ProviderError> {
        let gate = self.gate.clone();
        let stream = futures::stream::unfold(0u8, move |step| {
            let gate = gate.clone();
            async move {
                match step {
                    0 => Some((
                        Ok(StreamEvent::ReasoningDelta {
                            text: "plan ".into(),
                        }),
                        1,
                    )),
                    1 => Some((
                        Ok(StreamEvent::ReasoningDelta {
                            text: "steps".into(),
                        }),
                        2,
                    )),
                    2 => Some((
                        Ok(StreamEvent::TextDelta {
                            text: "Всё собрано. **RouterOS 7.21 сильно у".into(),
                        }),
                        3,
                    )),
                    3 => {
                        gate.notified().await;
                        Some((
                            Ok(StreamEvent::TextDelta {
                                text: "старела** (у вас декабрьская)".into(),
                            }),
                            4,
                        ))
                    }
                    4 => Some((
                        Ok(StreamEvent::MessageEnd {
                            stop: StopReason::EndTurn,
                        }),
                        5,
                    )),
                    _ => None,
                }
            }
        });
        Ok(Box::pin(stream))
    }

    async fn list_models(
        &self,
    ) -> Result<Vec<pled_harness_types::ModelInfo>, pled_harness_provider::ProviderError> {
        Ok(vec![self.model_info("mock-model")])
    }

    fn model_info(&self, model: &str) -> pled_harness_types::ModelInfo {
        pled_harness_provider::mock::MockProvider::new(self.id()).model_info(model)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mid_stream_snapshot_preserves_streamed_reasoning_and_assistant_text() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let provider = Arc::new(GatedDeltaProvider { gate: gate.clone() });
    let tmp = tempfile::tempdir().unwrap();
    let core = crate::session::session_tests::build_test_core_with(
        pled_harness_store::Store::open_in_memory().unwrap(),
        &tmp,
        provider,
        |_| {},
    )
    .await;
    let id = core
        .open_session(pled_harness_types::Attach::New {
            cwd: tmp.path().to_path_buf(),
            model: Some(pled_harness_types::ModelRoute::new("mock", "mock-model")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();

    session.submit_user_message("audit".into()).await.unwrap();

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok((_, Event::TextDelta { .. })) = rx.recv().await {
                break;
            }
        }
    })
    .await
    .expect("first text delta emitted");

    let snap = session.snapshot();
    let reasoning = snap.transcript.iter().find_map(|item| match &item.kind {
        pled_harness_types::TranscriptKind::Reasoning { text, complete } => {
            Some((text.clone(), *complete))
        }
        _ => None,
    });
    assert_eq!(
        reasoning,
        Some(("plan steps".into(), false)),
        "snapshot must preserve already emitted reasoning"
    );
    let (assistant_seq, mut assembled) = snap
        .transcript
        .iter()
        .find_map(|item| match &item.kind {
            pled_harness_types::TranscriptKind::Assistant {
                text,
                complete: false,
            } => Some((item.seq, text.clone())),
            _ => None,
        })
        .expect("snapshot must contain live assistant item");
    assert_eq!(assembled, "Всё собрано. **RouterOS 7.21 сильно у");

    gate.notify_one();

    let mut final_item_text = None;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match rx.recv().await {
                Ok((seq, Event::TextDelta { item_seq, text, .. }))
                    if seq > snap.seq && item_seq == assistant_seq =>
                {
                    assembled.push_str(&text);
                }
                Ok((seq, Event::ItemUpdated(item)))
                    if seq > snap.seq && item.seq == assistant_seq =>
                {
                    if let pled_harness_types::TranscriptKind::Assistant {
                        text,
                        complete: true,
                    } = item.kind
                    {
                        final_item_text = Some(text);
                    }
                }
                Ok((_, Event::TurnEnded { agent, .. })) if agent.is_main() => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    })
    .await
    .expect("turn finishes after releasing gate");

    let expected = "Всё собрано. **RouterOS 7.21 сильно устарела** (у вас декабрьская)";
    assert_eq!(assembled, expected);
    assert_eq!(final_item_text.as_deref(), Some(expected));
}
