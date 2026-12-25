use super::*;
use pled_harness_types::{
    CallId, PermissionRequest, Question, QuestionOption, QuestionOrigin, TurnId, TurnStop,
};

fn message(seq: u64, event: Event) -> ClientEvent {
    ClientEvent::Event {
        context: ClientEventContext::unscoped(),
        seq,
        event,
    }
}

fn delta(seq: u64) -> ClientEvent {
    message(
        seq,
        Event::TextDelta {
            agent: AgentId::main(),
            item_seq: 2,
            text: "hi".into(),
        },
    )
}

fn critical() -> [ClientEvent; 3] {
    [
        message(
            10001,
            Event::PermissionRequested(PermissionRequest {
                id: PermissionId::new("p"),
                agent: AgentId::main(),
                agent_name: "main".into(),
                call_id: CallId::new("c"),
                tool: "write".into(),
                title: "private".into(),
                detail: "private".into(),
                risk: None,
                created_at_ms: 1,
                project_rule: None,
            }),
        ),
        message(
            10002,
            Event::QuestionAsked(
                Question::new(
                    QuestionId::new("q"),
                    QuestionOrigin::new(AgentId::main(), "main", CallId::new("c")),
                    "private",
                    "private",
                    vec![
                        QuestionOption::new("yes", ""),
                        QuestionOption::new("no", ""),
                    ],
                    false,
                    1,
                )
                .unwrap(),
            ),
        ),
        message(
            10003,
            Event::TurnEnded {
                agent: AgentId::main(),
                turn: TurnId::new("t"),
                usage: None,
                stop: TurnStop::Failed {
                    message: "private".into(),
                },
            },
        ),
    ]
}

#[tokio::test]
async fn slow_ui_coalesces_a_delta_flood_without_silencing_prompts_or_finals() {
    let (tx, mut rx) = mpsc::channel(CAPACITY);
    let mut queue = Delivery::new(7, tx);
    let events = critical();
    assert_eq!(prompt(&events[0]), Some(Prompt::Permission));
    assert_eq!(prompt(&events[1]), Some(Prompt::Question));
    assert_eq!(prompt(&events[2]), None);
    for seq in 1..=10_000 {
        assert!(queue.forward(delta(seq)).await);
    }
    for event in events.clone() {
        assert!(queue.forward(event).await);
    }
    let mut markers = 0;
    let mut delivered = Vec::new();
    while let Ok((link, msg)) = rx.try_recv() {
        assert_eq!(link, 7);
        match msg {
            NetMsg::CatchUp(_) => markers += 1,
            NetMsg::Client(ClientEvent::Event {
                event: Event::TextDelta { .. },
                ..
            }) => {}
            NetMsg::Client(event) => delivered.push(event),
            _ => panic!("unexpected control message"),
        }
    }
    assert_eq!(markers, 1);
    assert_eq!(delivered, events);
    assert!(queue.forward(delta(10004)).await);
    assert!(matches!(
        rx.try_recv(),
        Ok((7, NetMsg::Client(ClientEvent::Event { seq: 10004, .. })))
    ));
}

#[tokio::test]
async fn even_a_queue_full_of_reliable_events_applies_backpressure_in_order() {
    let (tx, mut rx) = mpsc::channel(1);
    let mut queue = Delivery::new(1, tx);
    let expected = critical();
    let ((), received) = tokio::join!(
        async {
            for event in expected.clone() {
                assert!(queue.forward(event).await);
            }
        },
        async {
            let mut events = Vec::new();
            for _ in 0..3 {
                let (1, NetMsg::Client(event)) = rx.recv().await.unwrap() else {
                    panic!("lost a reliable event")
                };
                events.push(event);
            }
            events
        }
    );
    assert_eq!(received, expected);
    drop(rx);
    assert!(!queue.forward(delta(10004)).await);
}

#[test]
fn build_user_message_populates_idempotency_message_id() {
    let req = build_user_message("hello".into(), "msg-123".into());
    match req {
        Request::UserMessage {
            text, message_id, ..
        } => {
            assert_eq!(text, "hello");
            assert_eq!(message_id.as_deref(), Some("msg-123"));
        }
        other => panic!("unexpected request: {other:?}"),
    }
}

#[tokio::test]
async fn global_ui_events_pass_delivery_filter_while_noise_drops() {
    let (tx, mut rx) = mpsc::channel(CAPACITY);
    let mut queue = Delivery::new(3, tx);

    let models_ev = message(0, Event::ModelsUpdated { models: Vec::new() });
    let login_ev = message(
        0,
        Event::LoginProgress {
            provider: "openai".into(),
            stage: pled_harness_types::LoginStage::Waiting,
        },
    );
    let auth_ev = message(
        0,
        Event::AuthUpdated(pled_harness_types::ProviderAuthInfo {
            id: "openai".into(),
            display_name: "OpenAI".into(),
            auth_kind: "oauth".into(),
            detail: String::new(),
            recommended: true,
            state: pled_harness_types::AuthState::Configured,
            accounts: Vec::new(),
            active: None,
        }),
    );
    let noise_status = message(
        0,
        Event::SessionStatus {
            session: pled_harness_types::SessionId::new("ses_1"),
            status: pled_harness_types::SessionStatusKind::Working,
        },
    );

    assert!(queue.forward(noise_status).await);
    assert!(queue.forward(models_ev.clone()).await);
    assert!(queue.forward(login_ev.clone()).await);
    assert!(queue.forward(auth_ev.clone()).await);

    let mut received = Vec::new();
    while let Ok((3, NetMsg::Client(ev))) = rx.try_recv() {
        received.push(ev);
    }
    assert_eq!(received, vec![models_ev, login_ev, auth_ev]);
}
