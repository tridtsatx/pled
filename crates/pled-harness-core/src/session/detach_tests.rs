//! Detach commit, ownership, history and event invariants.

use std::sync::Arc;
use std::time::Duration;

use pled_harness_exec::TaskSpec;
use pled_harness_provider::mock::MockResponse;
use pled_harness_tools::ToolHost;
use pled_harness_types::{AgentId, AgentStatus, CallId, Event, Reply, Request, TurnStop};

use crate::rpc::hooks::{self, Point};
use crate::session::session_tests::{
    gated, setup_test_session, setup_test_session_with, sub_spec, wait_main_text,
    wait_main_turn_end, wait_until,
};

#[tokio::test(flavor = "multi_thread")]
async fn detach_reassigns_waiters_and_tasks_to_immutable_old_owner() {
    let (core, mock, tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    let original_main = session.main_agent().unwrap();
    // Parked halfway until the detached turn is stopped at the end.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    mock.push(gated("detached", &gate));
    session
        .submit_user_message("run pending work".into())
        .await
        .unwrap();
    // Under way: the turn has its message and is waiting on the model.
    wait_until(|| !mock.requests().is_empty()).await;

    let permission = pled_harness_types::PermissionRequest {
        id: pled_harness_types::PermissionId::generate(),
        agent: AgentId::main(),
        agent_name: "main".into(),
        call_id: CallId::generate(),
        tool: "write".into(),
        title: "Write owned.txt".into(),
        detail: "content".into(),
        risk: None,
        created_at_ms: pled_harness_types::now_ms(),
        project_rule: None,
    };
    let _permission_waiter = session
        .permissions
        .register(permission.clone())
        .expect("permission should register");
    let question = pled_harness_types::question::Question::new(
        pled_harness_types::QuestionId::generate(),
        pled_harness_types::question::QuestionOrigin::new(
            AgentId::main(),
            "main",
            CallId::generate(),
        ),
        "Pick",
        "Pick one",
        vec![
            pled_harness_types::question::QuestionOption::new("yes", ""),
            pled_harness_types::question::QuestionOption::new("no", ""),
        ],
        false,
        pled_harness_types::now_ms(),
    )
    .unwrap();
    let _question_waiter = session.questions.register(question.clone()).unwrap();
    let task = session
        .tasks
        .spawn(TaskSpec::new(
            session.id.clone(),
            AgentId::main(),
            "sleep 5",
            tmp.path(),
        ))
        .await
        .unwrap();
    session.store.upsert_task(&task).await.unwrap();

    let detached_id = session.detach_main_turn().await.unwrap();
    let fresh_main = session.main_agent().unwrap();
    assert!(Arc::ptr_eq(
        &session.agent_for_host(&AgentId::main()).unwrap(),
        &fresh_main
    ));
    assert!(Arc::ptr_eq(
        &session.agent_for_host(&detached_id).unwrap(),
        &original_main
    ));
    assert_eq!(session.permissions.pending()[0].agent, detached_id);
    assert_eq!(session.questions.pending()[0].agent, detached_id);
    assert_eq!(session.tasks.info(&task.id).unwrap().owner, detached_id);
    assert_eq!(
        session
            .store
            .list_tasks(&session.id)
            .await
            .unwrap()
            .into_iter()
            .find(|info| info.id == task.id)
            .unwrap()
            .owner,
        detached_id
    );
    let (next_item_seq, expected_next) = {
        let main = session.main_agent().unwrap();
        let transcript = main.transcript.lock().unwrap();
        // An empty detached tail starts at the initial live-only gap.
        let floor = transcript
            .tail
            .iter()
            .map(|item| item.seq.saturating_add(1))
            .max()
            .unwrap_or(crate::transcript::HISTORY_ITEM_BASE);
        (transcript.next_item_seq, floor)
    };
    assert_eq!(next_item_seq, expected_next);

    let host = crate::host::SessionHost {
        session: session.clone(),
        agent: AgentId::main(),
    };
    let after = host
        .spawn_task(TaskSpec::new(
            session.id.clone(),
            AgentId::main(),
            "sleep 5",
            tmp.path(),
        ))
        .await
        .unwrap();
    assert_eq!(
        session.tasks.info(&after.id).unwrap().owner,
        AgentId::main()
    );
    session.tasks.kill(&after.id).await.unwrap();
    if let Some(guard) = after.foreground {
        guard.delivered();
    }
    session.stop_agent(&detached_id).await.unwrap();
    session.tasks.kill(&task.id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn closed_session_rejects_prepared_detach_commit() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    // Parked halfway until the stop at the end.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    mock.push(gated("detached", &gate));
    session
        .submit_user_message("detach while open".into())
        .await
        .unwrap();
    let main = session.main_agent().unwrap();
    wait_until(|| main.is_running()).await;
    let plan = session.prepare_detach(&main);

    session
        .closed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let error = session.commit_detach(&main, plan).unwrap_err();
    assert!(error.to_string().contains("closed"));
    assert!(Arc::ptr_eq(&session.main_agent().unwrap(), &main));
    assert!(main.id().is_main());
    assert_eq!(session.agents.read().unwrap().len(), 1);

    session.stop_agent(&AgentId::main()).await.unwrap();
    wait_until(|| !main.is_running()).await;
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn test_detach_with_no_turn_running_fails() {
    let (core, _mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();

    let err = session.detach_main_turn().await.unwrap_err();
    assert!(
        err.to_string().contains("no turn is running"),
        "expected error about no turn running, got: {err}"
    );

    let reply = core.handle(&session_id, Request::DetachTurn).await;
    match reply {
        Reply::Error { message } => {
            assert!(
                message.contains("no turn is running"),
                "expected error message about no turn running, got: {message}"
            );
        }
        other => panic!("expected Reply::Error, got {other:?}"),
    }
}

/// A detach that lands after the turn took the agent but before it took its
/// message is refused, and the message is still answered. Going ahead would
/// hand the message to the detached id under a turn that then drops it as
/// not its own: the detach fails anyway, and the message has no turn left.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_has_not_taken_its_message_is_not_detached() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    let mut rx = core.subscribe(&session_id).unwrap();
    mock.push(MockResponse::Text("answered".into()));
    let claim = hooks::hold(session_id.as_str(), Point::TurnClaim);
    session.submit_user_message("hello".into()).await.unwrap();
    let main = session.main_agent().unwrap();
    assert!(main.is_running());

    let err = session.detach_main_turn().await.unwrap_err();
    assert!(err.to_string().contains("starting or ending"), "{err}");

    claim.add_permits(1);
    assert_eq!(wait_main_turn_end(&mut rx).await, TurnStop::Completed);
    assert_eq!(mock.requests().len(), 1);
    assert!(Arc::ptr_eq(&session.main_agent().unwrap(), &main));
}

#[tokio::test(flavor = "multi_thread")]
async fn test_detach_with_live_subagents_succeeds() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    let mut rx = core.subscribe(&session_id).unwrap();

    // Two live subagents must not block the detach: there is no live cap.
    // Every answer parks halfway until the test lets it go, so the
    // subagents stay live and the main turn stays detachable.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    for text in [
        "subagent 1 working...",
        "subagent 2 working...",
        "main turn...",
    ] {
        mock.push(gated(text, &gate));
    }

    for (name, prompt) in [("sub1", "work 1"), ("sub2", "work 2")] {
        session
            .spawn_agent(pled_harness_tools::AgentSpec {
                name: Some(name.into()),
                prompt: prompt.into(),
                tools: None,
                exclude_tools: None,
                fork: false,
                model: None,
                effort: None,
            })
            .await
            .unwrap();
    }

    session
        .submit_user_message("main work".into())
        .await
        .unwrap();
    wait_main_text(&mut rx).await;

    // Detach succeeds regardless of how many subagents are live.
    let detached_id = session.detach_main_turn().await.unwrap();
    assert!(!detached_id.is_main());
}

/// Detaching the main turn makes one more live subagent: refused at the cap.
#[tokio::test(flavor = "multi_thread")]
async fn test_detach_is_refused_at_the_live_cap() {
    let (core, mock, _tmp, session_id) = setup_test_session_with(|c| c.agents.max_live = 1).await;
    let session = core.session(&session_id).unwrap();

    mock.push(MockResponse::Slow {
        delay: Duration::from_secs(30),
        text: "subagent working...".into(),
    });
    session.spawn_agent(sub_spec("sub")).await.unwrap();
    // Parked until the test ends: the turn cannot finish before the detach.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    mock.push(gated("main turn...", &gate));
    session
        .submit_user_message("main work".into())
        .await
        .unwrap();
    let main = session.main_agent().unwrap();
    wait_until(|| main.is_running()).await;

    let err = session.detach_main_turn().await.unwrap_err();
    assert!(
        err.to_string().contains("maximum live subagents (1)"),
        "unexpected error: {err}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_detach_turn_events_carry_new_id_and_none_carry_main() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();

    // The answer parks halfway until the test lets it go: the turn is
    // detached mid-answer, and the rest streams after the detach.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    mock.push(gated("word1 word2 word3 word4 word5", &gate));

    let mut rx = core.subscribe(&session_id).unwrap();

    session
        .submit_user_message("start long work".into())
        .await
        .unwrap();
    wait_main_text(&mut rx).await;

    // Now detach the turn!
    let reply = core.handle(&session_id, Request::DetachTurn).await;
    let detached_id = match reply {
        Reply::TurnDetached { agent } => agent,
        other => panic!("expected TurnDetached, got {other:?}"),
    };
    assert!(!detached_id.is_main());
    gate.add_permits(1);

    // Collect subsequent events until TurnEnded
    let mut saw_subsequent_delta = false;
    let mut saw_turn_ended = false;

    loop {
        let deadline = tokio::time::sleep(Duration::from_secs(3));
        tokio::pin!(deadline);
        tokio::select! {
            _ = &mut deadline => break,
            res = rx.recv() => {
                if let Ok((_seq, event)) = res {
                    match event {
                        Event::TextDelta { agent, .. } => {
                            // Any subsequent delta must NOT carry main
                            assert_eq!(agent, detached_id, "delta after detach must carry detached_id");
                            saw_subsequent_delta = true;
                        }
                        Event::TurnEnded { agent, stop, .. } if agent == detached_id => {
                            assert_eq!(stop, TurnStop::Completed);
                            saw_turn_ended = true;
                            break;
                        }
                        Event::TurnEnded { agent, .. } if agent.is_main() => {
                            panic!("turn ended event must not be emitted for main agent after detach");
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    assert!(saw_subsequent_delta || saw_turn_ended);
    assert!(saw_turn_ended);
}

#[tokio::test(flavor = "multi_thread")]
async fn test_fresh_main_history_equals_conversation_as_it_stood_before_detached_turn() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    // Subscribed before the first submit: a turn that ends before the test
    // looks must not take its `TurnEnded` with it.
    let mut rx = core.subscribe(&session_id).unwrap();

    // Turn 1 completes normally on main
    mock.push(MockResponse::Text("Response 1".into()));
    session
        .submit_user_message("Message 1".into())
        .await
        .unwrap();

    // Each wait gets its own deadline: one shared budget across three waits
    // made this test fail under load, since a slow first turn left the later
    // ones with whatever time was left over.
    loop {
        let deadline = tokio::time::sleep(Duration::from_secs(3));
        tokio::pin!(deadline);
        tokio::select! {
            _ = &mut deadline => panic!("timed out waiting for Turn 1 to complete"),
            res = rx.recv() => {
                if let Ok((_seq, Event::TurnEnded { agent, .. })) = res
                    && agent.is_main()
                {
                    break;
                }
            }
        }
    }

    // The user message, the environment update of the first request, the answer.
    let main_before = session.main_agent().unwrap();
    let hist_before = main_before.history.lock().unwrap().messages.clone();
    assert_eq!(hist_before.len(), 3);
    assert_eq!(hist_before[0].text(), "Message 1");
    assert!(hist_before[1].text().contains("Working directory"));
    assert_eq!(hist_before[2].text(), "Response 1");

    // Turn 2 begins on main, parks halfway through its answer and is
    // detached there. It stays parked: its report to the fresh main is not
    // what this test is about.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    mock.push(gated("Long response to message 2", &gate));
    session
        .submit_user_message("Message 2 (to be detached)".into())
        .await
        .unwrap();
    wait_main_text(&mut rx).await;

    let detached_id = session.detach_main_turn().await.unwrap();
    assert!(!detached_id.is_main());

    // Verify fresh main agent's history
    let fresh_main = session.main_agent().unwrap();
    let fresh_hist = fresh_main.history.lock().unwrap().messages.clone();
    assert_eq!(
        fresh_hist.len(),
        3,
        "fresh main history must carry exactly the conversation before Turn 2"
    );
    assert_eq!(fresh_hist[0].text(), "Message 1");
    assert_eq!(fresh_hist[2].text(), "Response 1");

    // Main agent is NOT running and has its own turn lock
    assert!(!fresh_main.is_running());

    // Send a new message on fresh main immediately; it must not block on the detached turn!
    mock.push(MockResponse::Text("Response 3 to fresh message".into()));
    session
        .submit_user_message("Message 3 on fresh main".into())
        .await
        .unwrap();

    let mut saw_main_turn_3_ended = false;
    while !saw_main_turn_3_ended {
        let deadline = tokio::time::sleep(Duration::from_secs(3));
        tokio::pin!(deadline);
        tokio::select! {
            _ = &mut deadline => panic!("timed out waiting for Turn 3 on fresh main"),
            res = rx.recv() => {
                if let Ok((_seq, Event::TurnEnded { agent, .. })) = res
                    && agent.is_main()
                {
                    saw_main_turn_3_ended = true;
                }
            }
        }
    }
    assert!(saw_main_turn_3_ended);

    let final_main_hist = session
        .main_agent()
        .unwrap()
        .history
        .lock()
        .unwrap()
        .messages
        .clone();
    // The copied history already carries the environment: it is not said twice.
    assert_eq!(final_main_hist.len(), 5);
    assert_eq!(final_main_hist[0].text(), "Message 1");
    assert_eq!(final_main_hist[2].text(), "Response 1");
    assert_eq!(final_main_hist[3].text(), "Message 3 on fresh main");
    assert_eq!(final_main_hist[4].text(), "Response 3 to fresh message");
}

#[tokio::test(flavor = "multi_thread")]
async fn detach_copies_persisted_pending_steer_with_original_seq() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    let main = session.main_agent().unwrap();

    mock.push(MockResponse::ToolCalls {
        text: None,
        calls: vec![("block_tool".into(), serde_json::json!({}))],
    });
    session.submit_user_message("first".into()).await.unwrap();
    wait_until(|| main.status() == AgentStatus::RunningTool).await;
    session
        .submit_user_message("pending steer".into())
        .await
        .unwrap();

    let detached_id = session.detach_main_turn().await.unwrap();
    let stored = session
        .store
        .load_messages(&session.id, &detached_id)
        .await
        .unwrap();
    // The user message, the environment update, the tool call, the pending steer.
    assert_eq!(stored.len(), 4);
    assert_eq!(stored[0].seq, 0);
    assert_eq!(stored[0].message.text(), "first");
    assert!(stored[1].message.text().contains("Working directory"));
    assert_eq!(stored[2].seq, 2);
    assert!(stored[2].message.has_tool_uses());
    assert_eq!(stored[3].seq, 3);
    assert_eq!(stored[3].message.text(), "pending steer");

    let fresh_main = session.main_agent().unwrap();
    {
        let fresh_history = fresh_main.history.lock().unwrap();
        assert!(fresh_history.messages.is_empty());
    }

    let detached = session.agent(&detached_id).unwrap();
    assert!(detached.has_pending_user_messages());
    session.stop_agent(&detached_id).await.unwrap();
    wait_until(|| !detached.is_running()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn detach_upsert_failure_keeps_running_main_and_pending_reservations() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    mock.push(MockResponse::ToolCalls {
        text: None,
        calls: vec![("block_tool".into(), serde_json::json!({}))],
    });
    session
        .submit_user_message("running prompt".into())
        .await
        .unwrap();
    let main = session.main_agent().unwrap();
    wait_until(|| main.status() == AgentStatus::RunningTool).await;
    session
        .submit_user_message("pending steer".into())
        .await
        .unwrap();

    let main_id = main.id();
    let history = main.history.lock().unwrap().clone();
    let next_seq = history.next_seq;
    let baseline = main
        .history_before_turn
        .lock()
        .unwrap()
        .as_ref()
        .map(|history| (history.messages.len(), history.next_seq));
    let prompt = main.prompt();
    let pending_seq = main.persisted_pending_user_messages()[0].0;
    session.store.set_fault_injection(true);

    let error = session.detach_main_turn().await.unwrap_err();
    assert!(error.to_string().contains("store"), "got: {error}");
    let current = session.main_agent().unwrap();
    assert!(Arc::ptr_eq(&current, &main));
    assert_eq!(current.id(), main_id);
    assert!(current.is_running());
    assert_eq!(current.history.lock().unwrap().next_seq, next_seq);
    assert!(current.has_pending_user_messages());
    assert_eq!(current.persisted_pending_user_messages()[0].0, pending_seq);
    assert_eq!(
        current
            .history_before_turn
            .lock()
            .unwrap()
            .as_ref()
            .map(|history| (history.messages.len(), history.next_seq)),
        baseline
    );
    assert_eq!(current.prompt(), prompt);
    assert_eq!(session.agents.read().unwrap().len(), 1);

    session.store.set_fault_injection(false);
    session.stop_agent(&main_id).await.unwrap();
    wait_until(|| !main.is_running()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn detach_store_failure_keeps_main_state_and_pending_seq() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    mock.push(MockResponse::ToolCalls {
        text: None,
        calls: vec![("block_tool".into(), serde_json::json!({}))],
    });
    session
        .submit_user_message("running prompt".into())
        .await
        .unwrap();
    let main = session.main_agent().unwrap();
    wait_until(|| main.status() == AgentStatus::RunningTool).await;
    session
        .submit_user_message("pending steer".into())
        .await
        .unwrap();
    let next_seq = main.history.lock().unwrap().next_seq;
    let pending_seq = main.persisted_pending_user_messages()[0].0;
    session.store.set_fault_injection(true);

    assert!(session.detach_main_turn().await.is_err());
    let current = session.main_agent().unwrap();
    assert!(Arc::ptr_eq(&current, &main));
    assert!(current.id().is_main());
    assert!(current.is_running());
    assert_eq!(current.history.lock().unwrap().next_seq, next_seq);
    assert!(current.has_pending_user_messages());
    assert_eq!(current.persisted_pending_user_messages()[0].0, pending_seq);
    assert_eq!(session.agents.read().unwrap().len(), 1);

    session.store.set_fault_injection(false);
    session.stop_agent(&AgentId::main()).await.unwrap();
    wait_until(|| !main.is_running()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn detach_orders_waiting_submit_on_fresh_main() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();
    let mut events = core.subscribe(&session_id).unwrap();
    // Parked halfway until the detached turn is stopped.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    mock.push(gated("detached answer", &gate));
    mock.push(MockResponse::Text("fresh answer".into()));
    session
        .submit_user_message("before detach".into())
        .await
        .unwrap();
    let original_main = session.main_agent().unwrap();
    // The turn has taken its parked answer: the fresh main's turn gets the
    // other one, whichever asks first afterwards.
    wait_until(|| mock.requests().len() == 1).await;

    // Both queue on the submit lock, the detach first: each is polled once,
    // up to its wait there, before the lock is let go.
    let submit_guard = session.submit_lock.lock().await;
    let mut detach = Box::pin(session.detach_main_turn());
    assert!(futures::poll!(&mut detach).is_pending());
    let mut submit = Box::pin(session.submit_user_message("after detach".into()));
    assert!(futures::poll!(&mut submit).is_pending());
    drop(submit_guard);

    let (detached, submitted) = tokio::join!(detach, submit);
    let detached_id = detached.unwrap();
    submitted.unwrap();
    session.stop_agent(&detached_id).await.unwrap();

    assert_eq!(wait_main_turn_end(&mut events).await, TurnStop::Completed);
    let fresh_main = session.main_agent().unwrap();
    assert!(!Arc::ptr_eq(&fresh_main, &original_main));
    assert!(
        fresh_main
            .history
            .lock()
            .unwrap()
            .messages
            .iter()
            .any(|message| message.text() == "after detach")
    );
    assert!(
        !original_main
            .history
            .lock()
            .unwrap()
            .messages
            .iter()
            .any(|message| message.text() == "after detach")
    );
    wait_until(|| !original_main.is_running()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn test_detached_agent_reaches_terminal_status_when_finished() {
    let (core, mock, _tmp, session_id) = setup_test_session().await;
    let session = core.session(&session_id).unwrap();

    // Parked halfway until it has been detached.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    mock.push(gated("Finished answer from subagent", &gate));

    let mut rx = core.subscribe(&session_id).unwrap();
    session
        .submit_user_message("task to detach".into())
        .await
        .unwrap();
    wait_main_text(&mut rx).await;

    let detached_id = session.detach_main_turn().await.unwrap();
    gate.add_permits(1);

    // Wait until the detached agent turn completes
    let mut saw_agent_updated_finished = false;
    loop {
        let deadline = tokio::time::sleep(Duration::from_secs(3));
        tokio::pin!(deadline);
        tokio::select! {
            _ = &mut deadline => panic!("timed out waiting for detached agent to finish"),
            res = rx.recv() => {
                if let Ok((_seq, event)) = res {
                    match event {
                        Event::AgentUpdated(info) if info.id == detached_id => {
                            if info.status == AgentStatus::Finished {
                                saw_agent_updated_finished = true;
                            }
                        }
                        Event::TurnEnded { agent, stop, .. } if agent == detached_id => {
                            assert_eq!(stop, TurnStop::Completed);
                            if saw_agent_updated_finished {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    assert!(saw_agent_updated_finished);
    let detached_agent = session.agent(&detached_id).unwrap();
    assert_eq!(detached_agent.info().status, AgentStatus::Finished);
}
