//! A subagent that backgrounds a task and ends its turn sleeps on it instead
//! of finishing: `<task_finished>` wakes it, and only then does it report.

use super::*;

const WAIT_GUARD: Duration = Duration::from_secs(30);

fn waiting_subagent(session: &Arc<Session>, id: &str) -> Arc<Agent> {
    let sub_id = AgentId::new(id);
    let mut history = History::default();
    history.push(Message::user("work"));
    let sub = Arc::new(Agent::new(
        sub_id.clone(),
        AgentInfo {
            id: sub_id.clone(),
            name: "waiter".into(),
            kind: AgentKind::Sub,
            status: AgentStatus::Idle,
            activity: None,
            started_at_ms: pled_harness_types::now_ms(),
            finished_at_ms: None,
            tokens_in: 0,
            tokens_out: 0,
            model: ModelRoute::new("barrier", "mock-model"),
            effort: pled_harness_types::Effort::Medium,
            parent: Some(AgentId::main()),
            summary: None,
            error: None,
        },
        history,
        ToolRegistry::new(),
        200,
        Some("work".into()),
    ));
    session
        .agents
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(sub_id, sub.clone());
    sub
}

/// A background task the subagent owns, still running.
async fn background_task(
    session: &Arc<Session>,
    owner: &AgentId,
    cwd: &std::path::Path,
) -> pled_harness_types::TaskInfo {
    let mut spec = pled_harness_exec::TaskSpec::new(
        session.id.clone(),
        owner.clone(),
        "sleep 300",
        cwd.to_path_buf(),
    );
    spec.background = true;
    session.tasks.spawn(spec).await.unwrap()
}

async fn wait_until_idle(agent: &Agent) {
    timeout(WAIT_GUARD, async {
        while agent.is_running() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the turn never released the agent");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_with_a_running_task_waits_and_is_woken_by_its_end() {
    let provider = BlockingProvider::new(false);
    let (temp, session, main, _session_id) = test_session(provider.clone()).await;
    main.request_stop();
    let sub = waiting_subagent(&session, "agt-waits-for-task");
    let sub_id = sub.id();
    let task = background_task(&session, &sub_id, temp.path()).await;
    assert!(session.has_running_tasks_for(&sub_id));
    assert!(!session.has_running_tasks_for(&AgentId::main()));
    let mut events = session.events.subscribe();

    start_turn(session.clone(), sub.clone());
    let turn = wait_for_turn_start(&mut events, &sub_id).await;
    wait_for_turn_end(&mut events, &sub_id, &turn).await;
    wait_until_idle(&sub).await;

    // Parked: live, idle, history kept, nothing reported to the parent.
    let info = sub.info();
    assert_eq!(info.status, AgentStatus::Idle);
    assert_eq!(
        info.activity.as_deref(),
        Some(super::super::WAITING_ON_TASK)
    );
    assert!(info.finished_at_ms.is_none());
    assert!(!sub.history.lock().unwrap().messages.is_empty());
    assert!(
        !main
            .injections
            .peek_all()
            .iter()
            .any(|item| matches!(item, Injection::AgentFinished { .. })),
        "a waiting subagent must not report yet"
    );

    // The task ends: its notice wakes the subagent, which then finishes.
    session.tasks.kill(&task.id).await.unwrap();
    let ended = session.tasks.info(&task.id).unwrap();
    assert!(ended.status.is_terminal());
    assert!(!session.has_running_tasks_for(&sub_id));
    session.inject_and_wake(
        &sub,
        Injection::TaskFinished {
            task: ended,
            tail: "build output".into(),
        },
    );
    let woken = wait_for_turn_start(&mut events, &sub_id).await;
    wait_for_turn_end(&mut events, &sub_id, &woken).await;
    assert_eq!(sub.status(), AgentStatus::Finished);
    assert!(sub.history.lock().unwrap().messages.is_empty());
    let saw_notice = provider.requests().iter().any(|request| {
        user_texts(request)
            .iter()
            .any(|text| text.contains("<task_finished") && text.contains("build output"))
    });
    assert!(
        saw_notice,
        "the woken turn must show the model the task's end"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_subagent_can_still_be_stopped() {
    let provider = BlockingProvider::new(false);
    let (temp, session, main, _session_id) = test_session(provider.clone()).await;
    main.request_stop();
    let sub = waiting_subagent(&session, "agt-stopped-while-waiting");
    let sub_id = sub.id();
    let task = background_task(&session, &sub_id, temp.path()).await;
    let mut events = session.events.subscribe();

    start_turn(session.clone(), sub.clone());
    let turn = wait_for_turn_start(&mut events, &sub_id).await;
    wait_for_turn_end(&mut events, &sub_id, &turn).await;
    wait_until_idle(&sub).await;
    assert_eq!(sub.status(), AgentStatus::Idle);

    session.stop_agent(&sub_id).await.unwrap();
    assert_eq!(sub.status(), AgentStatus::Stopped);

    // A stopped agent is not live: the end of its task does not restart it.
    session.tasks.kill(&task.id).await.unwrap();
    let ended = session.tasks.info(&task.id).unwrap();
    session.inject_and_wake(
        &sub,
        Injection::TaskFinished {
            task: ended,
            tail: String::new(),
        },
    );
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(!sub.is_running());
    assert_eq!(sub.status(), AgentStatus::Stopped);
    assert_eq!(provider.requests().len(), 1, "no turn after the stop");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_without_a_running_task_still_finishes_at_once() {
    let provider = BlockingProvider::new(false);
    let (_temp, session, main, _session_id) = test_session(provider.clone()).await;
    main.request_stop();
    let sub = waiting_subagent(&session, "agt-no-task");
    let sub_id = sub.id();
    let mut events = session.events.subscribe();

    start_turn(session.clone(), sub.clone());
    let turn = wait_for_turn_start(&mut events, &sub_id).await;
    wait_for_turn_end(&mut events, &sub_id, &turn).await;
    assert_eq!(sub.status(), AgentStatus::Finished);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_task_notices_wake_a_waiting_subagent() {
    let provider = BlockingProvider::new(false);
    let (temp, session, main, _session_id) = test_session(provider.clone()).await;
    main.request_stop();
    let sub = waiting_subagent(&session, "agt-notice-kinds");
    let sub_id = sub.id();
    let task = background_task(&session, &sub_id, temp.path()).await;
    let mut events = session.events.subscribe();

    start_turn(session.clone(), sub.clone());
    let turn = wait_for_turn_start(&mut events, &sub_id).await;
    wait_for_turn_end(&mut events, &sub_id, &turn).await;
    wait_until_idle(&sub).await;

    // A notice that is not a task's end leaves it asleep.
    session.inject_and_wake(&sub, Injection::SystemNotice("fyi".into()));
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(!sub.is_running());
    assert_eq!(provider.requests().len(), 1);
    session.tasks.kill(&task.id).await.unwrap();
}
