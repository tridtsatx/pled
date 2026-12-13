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
