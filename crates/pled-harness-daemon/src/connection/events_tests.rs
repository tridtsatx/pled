//! Session barriers, filtering and recovery after lag.

use super::super::wire::{stop_wire_writer, wire_tests::test_wire};
use super::*;
use pled_harness_types::{ServerMessage, SessionId, state::ToastLevel};

#[tokio::test(start_paused = true)]
async fn forwarder_filters_unsubscribed_agents_and_coalesces_their_updates() {
    let (event_tx, _) = broadcast::channel(64);
    let subscription = event_tx.subscribe();
    let (wire, mut wire_rx, writer) = test_wire(64);
    let (_snapshot_tx, snapshot_rx) = watch::channel(Some(0));
    let (_barrier_tx, barrier_rx) = watch::channel(true);
    let interest = crate::interest::new_shared();
    crate::interest::apply(&interest, vec![pled_harness_types::AgentId::main()], false);
    let forwarder = spawn_session_forwarder(
        subscription,
        snapshot_rx,
        barrier_rx,
        wire.clone(),
        Arc::new(AtomicUsize::new(0)),
        interest,
    );
    let sub = pled_harness_types::AgentId::new("sub-1");
    let agent = |activity: &str| pled_harness_types::AgentInfo {
        id: sub.clone(),
        name: "sub".into(),
        kind: pled_harness_types::AgentKind::Sub,
        status: pled_harness_types::AgentStatus::Thinking,
        activity: Some(activity.into()),
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: pled_harness_types::ModelRoute::new("mock", "mock-model"),
        effort: pled_harness_types::Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    };
    let delta = |agent: &pled_harness_types::AgentId| Event::TextDelta {
        agent: agent.clone(),
        item_seq: 1,
        text: "x".into(),
    };

    // The first update announces the agent; after that its stream is filtered and
    // its updates are held, while main's delta goes straight through.
    event_tx
        .send((1, Event::AgentUpdated(agent("start"))))
        .unwrap();
    for seq in 2..=20u64 {
        event_tx
            .send((seq, Event::AgentUpdated(agent(&format!("step {seq}")))))
            .unwrap();
    }
    event_tx
        .send((21, delta(&pled_harness_types::AgentId::main())))
        .unwrap();
    event_tx.send((22, delta(&sub))).unwrap();

    let mut received = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1_500);
    while let Ok(Some(line)) = tokio::time::timeout_at(deadline, wire_rx.recv()).await {
        if let ServerMessage::Event { seq, event } = serde_json::from_str(line.trim()).unwrap() {
            received.push((seq, event));
        }
    }
    // The held update cannot go out as seq 20 after 21 was sent: it rides on the
    // filtered delta's seq 22, still carrying the latest state.
    let seqs: Vec<u64> = received.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(seqs, vec![1, 21, 22]);
    assert!(matches!(
        &received[2].1,
        Event::AgentUpdated(info) if info.activity.as_deref() == Some("step 20")
    ));
    forwarder.stop().await;
    stop_wire_writer(wire, writer).await;
}

#[tokio::test]
async fn global_recovery_orders_retained_state_and_resync() {
    let session = SessionId::new("global-recovery");
    let (event_tx, mut receiver) = broadcast::channel(2);
    for (seq, status) in [
        (1, pled_harness_types::SessionStatusKind::Working),
        (2, pled_harness_types::SessionStatusKind::NeedsInput),
        (3, pled_harness_types::SessionStatusKind::Done),
    ] {
        event_tx
            .send((
                seq,
                Event::SessionStatus {
                    session: session.clone(),
                    status,
                },
            ))
            .unwrap();
    }
    assert!(matches!(
        receiver.recv().await,
        Err(broadcast::error::RecvError::Lagged(1))
    ));

    let (wire, mut wire_rx, writer) = test_wire(8);
    let mut last_seq = 0;
    assert!(
        recover_global(
            &mut receiver,
            &wire,
            &AtomicUsize::new(0),
            &mut last_seq,
            || {
                vec![Event::SessionStatus {
                    session: session.clone(),
                    status: pled_harness_types::SessionStatusKind::Idle,
                }]
            },
        )
        .await
    );

    for (expected_seq, expected_status) in [
        (2, pled_harness_types::SessionStatusKind::NeedsInput),
        (3, pled_harness_types::SessionStatusKind::Done),
        (4, pled_harness_types::SessionStatusKind::Idle),
    ] {
        let message: ServerMessage = tokio::time::timeout(Duration::from_secs(1), wire_rx.recv())
            .await
            .unwrap()
            .map(|line| serde_json::from_str(line.trim()).unwrap())
            .unwrap();
        assert!(matches!(
            message,
            ServerMessage::Event { seq, event: Event::SessionStatus { session: actual, status } }
            if seq == expected_seq && actual == session && status == expected_status
        ));
    }
    let marker: ServerMessage = tokio::time::timeout(Duration::from_secs(1), wire_rx.recv())
        .await
        .unwrap()
        .map(|line| serde_json::from_str(line.trim()).unwrap())
        .unwrap();
    assert!(matches!(
        marker,
        ServerMessage::Resync { current_seq: None }
    ));
    assert!(wire_rx.try_recv().is_err());

    event_tx
        .send((
            4,
            Event::SessionStatus {
                session: session.clone(),
                status: pled_harness_types::SessionStatusKind::Working,
            },
        ))
        .unwrap();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(1), receiver.recv()).await,
        Ok(Ok((4, Event::SessionStatus { .. })))
    ));
    stop_wire_writer(wire, writer).await;
}

#[tokio::test(start_paused = true)]
async fn attach_barrier_orders_reply_and_filters_snapshot_events() {
    let (event_tx, _) = broadcast::channel(16);
    let subscription = event_tx.subscribe();
    let (wire, mut wire_rx, writer) = test_wire(16);
    let (snapshot_tx, snapshot_rx) = watch::channel(None);
    let (barrier_tx, barrier_rx) = watch::channel(false);
    let forwarder = spawn_session_forwarder(
        subscription,
        snapshot_rx,
        barrier_rx,
        wire.clone(),
        Arc::new(AtomicUsize::new(0)),
        crate::interest::new_shared(),
    );

    event_tx
        .send((
            5,
            Event::Toast {
                level: ToastLevel::Info,
                title: "stale".into(),
                detail: None,
            },
        ))
        .unwrap();
    event_tx
        .send((
            7,
            Event::Toast {
                level: ToastLevel::Info,
                title: "live".into(),
                detail: None,
            },
        ))
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(20), wire_rx.recv())
            .await
            .is_err()
    );
    assert!(wire.send_reply(2, Reply::Ok).await);
    snapshot_tx.send(Some(6)).unwrap();
    barrier_tx.send(true).unwrap();

    let first: ServerMessage = serde_json::from_str(wire_rx.recv().await.unwrap().trim()).unwrap();
    assert!(matches!(
        first,
        ServerMessage::Reply {
            id: 2,
            reply: Reply::Ok
        }
    ));
    let second: ServerMessage = serde_json::from_str(wire_rx.recv().await.unwrap().trim()).unwrap();
    assert!(matches!(second, ServerMessage::Event { seq: 7, .. }));
    assert!(wire_rx.try_recv().is_err());
    forwarder.stop().await;
    stop_wire_writer(wire, writer).await;
}

#[tokio::test]
async fn lagged_receiver_sends_resync_before_retained_events() {
    let (event_tx, _) = broadcast::channel(4);
    let subscription = event_tx.subscribe();
    let (wire, mut wire_rx, writer) = test_wire(16);
    let (snapshot_tx, snapshot_rx) = watch::channel(Some(0));
    let (barrier_tx, barrier_rx) = watch::channel(true);
    snapshot_tx.send(Some(0)).unwrap();
    barrier_tx.send(true).unwrap();
    let forwarder = spawn_session_forwarder(
        subscription,
        snapshot_rx,
        barrier_rx,
        wire.clone(),
        Arc::new(AtomicUsize::new(0)),
        crate::interest::new_shared(),
    );

    for seq in 1..=32 {
        event_tx
            .send((
                seq,
                Event::Toast {
                    level: ToastLevel::Info,
                    title: format!("event-{seq}"),
                    detail: None,
                },
            ))
            .unwrap();
    }

    let marker: ServerMessage = tokio::time::timeout(Duration::from_secs(1), async {
        let line = wire_rx.recv().await.unwrap();
        serde_json::from_str(line.trim()).unwrap()
    })
    .await
    .unwrap();
    assert!(matches!(
        marker,
        ServerMessage::Resync {
            current_seq: Some(29)
        }
    ));
    for seq in 29..=32 {
        let event: ServerMessage = tokio::time::timeout(Duration::from_secs(1), wire_rx.recv())
            .await
            .unwrap()
            .map(|line| serde_json::from_str(line.trim()).unwrap())
            .unwrap();
        assert!(matches!(event, ServerMessage::Event { seq: actual, .. } if actual == seq));
    }
    event_tx
        .send((
            33,
            Event::Toast {
                level: ToastLevel::Info,
                title: "event-33".into(),
                detail: None,
            },
        ))
        .unwrap();
    let event: ServerMessage = tokio::time::timeout(Duration::from_secs(1), wire_rx.recv())
        .await
        .unwrap()
        .map(|line| serde_json::from_str(line.trim()).unwrap())
        .unwrap();
    assert!(matches!(event, ServerMessage::Event { seq: 33, .. }));
    forwarder.stop().await;
    stop_wire_writer(wire, writer).await;
}

#[tokio::test]
async fn live_session_status_events_only_emits_working_and_needs_input() {
    use std::collections::BTreeMap;

    use pled_harness_core::{Core, CoreDeps};
    use pled_harness_exec::TaskManager;
    use pled_harness_mcp::McpPool;
    use pled_harness_provider::ProviderRegistry;
    use pled_harness_provider::mock::MockProvider;
    use pled_harness_tools::builtin_tools;
    use pled_harness_types::{
        AgentStatus, Attach, CallId, Config, ExecConfig, ModelRoute, PermissionId,
        PermissionRequest, SessionStatusKind, WebConfig,
    };

    let tmp = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(tmp.path());
    let mut config = Config::default();
    config.providers.insert(
        "mock".to_string(),
        pled_harness_types::ProviderConfig::default(),
    );
    config.provider.default = Some("mock/mock-model".to_string());
    let config = Arc::new(config);

    let mock = Arc::new(MockProvider::new("mock"));
    let mut providers = ProviderRegistry::empty();
    providers.insert(mock);
    providers.set_default_route(Some(ModelRoute::new("mock", "mock-model")));
    let store = crate::wiring::shared_store(&paths.db_file()).unwrap();
    let marketplace = Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
        Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
        paths.cache_dir.join("marketplace"),
        paths.cache_dir.join("plugins"),
        pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
    ));
    let core = Core::new(CoreDeps {
        marketplace,
        config,
        paths,
        providers: Arc::new(providers),
        tools: builtin_tools(&WebConfig::default()),
        tasks: TaskManager::new(tmp.path().to_path_buf(), ExecConfig::default()),
        mcp: McpPool::new(BTreeMap::new(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store,
        app_version: "0.1.0".to_string(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    })
    .await;

    let idle_id = core
        .open_session_with_id(
            Attach::New {
                cwd: tmp.path().to_path_buf(),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            SessionId::new("s-idle"),
        )
        .await
        .unwrap();
    assert!(live_session_status_events(&core).is_empty());

    let working_id = core
        .open_session_with_id(
            Attach::New {
                cwd: tmp.path().to_path_buf(),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            SessionId::new("s-working"),
        )
        .await
        .unwrap();
    let working_main = core.session(&working_id).unwrap().main_agent().unwrap();
    let _turn = working_main.turn_lock.try_lock().unwrap();
    working_main.set_status(AgentStatus::Thinking, None);

    let needs_input_id = core
        .open_session_with_id(
            Attach::New {
                cwd: tmp.path().to_path_buf(),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            SessionId::new("s-needs-input"),
        )
        .await
        .unwrap();
    let _rx = core
        .session(&needs_input_id)
        .unwrap()
        .permissions
        .register(PermissionRequest {
            id: PermissionId::new("p1"),
            agent: pled_harness_types::AgentId::main(),
            agent_name: "main".to_owned(),
            call_id: CallId::new("c1"),
            tool: "bash".to_owned(),
            title: "Run command".to_owned(),
            detail: "echo hi".to_owned(),
            risk: None,
            created_at_ms: 0,
            project_rule: None,
        })
        .unwrap();

    let emitted = live_session_status_events(&core);
    assert_eq!(emitted.len(), 2);
    assert!(emitted.iter().any(|ev| matches!(
        ev,
        Event::SessionStatus { session, status: SessionStatusKind::Working } if *session == working_id
    )));
    assert!(emitted.iter().any(|ev| matches!(
        ev,
        Event::SessionStatus { session, status: SessionStatusKind::NeedsInput } if *session == needs_input_id
    )));
    assert!(!emitted.iter().any(|ev| matches!(
        ev,
        Event::SessionStatus { session, .. } if *session == idle_id
    )));
}
