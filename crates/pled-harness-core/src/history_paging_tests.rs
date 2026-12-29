use super::*;
use crate::agent::{Agent, History};
use pled_harness_types::{AgentInfo, AgentKind, SessionId, TranscriptItem};

async fn read_all(core: &Core, session: &SessionId, id: &AgentId, limit: u32) -> Vec<String> {
    let mut before_seq = None;
    let mut seen = Vec::new();
    loop {
        let reply = core
            .handle(
                session,
                Request::GetHistory {
                    agent: id.clone(),
                    before_seq,
                    limit,
                },
            )
            .await;
        let Reply::History {
            items, has_more, ..
        } = reply
        else {
            panic!("{reply:?}")
        };
        for item in items.into_iter().rev() {
            assert!(before_seq.is_none_or(|before| item.seq < before));
            before_seq = Some(item.seq);
            match item.kind {
                TranscriptKind::User { text } | TranscriptKind::Assistant { text, .. } => {
                    seen.push(text)
                }
                _ => {}
            }
        }
        if !has_more {
            break;
        }
    }
    seen.reverse();
    seen
}

async fn store_page(core: &Core, id: &SessionId, before_seq: Option<u64>) -> Vec<TranscriptItem> {
    let reply = core
        .handle(
            id,
            Request::GetHistory {
                agent: AgentId::main(),
                before_seq,
                limit: 32,
            },
        )
        .await;
    let Reply::History {
        items,
        has_more: false,
        ..
    } = reply
    else {
        panic!("{reply:?}")
    };
    items
}

#[tokio::test]
async fn live_and_paged_user_images_have_the_same_seqs() {
    let (core, mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    mock.push(MockResponse::Text("seen".into()));
    let image = pled_harness_types::ImageSource::Stored {
        hash: "a".repeat(64),
        mime: "image/png".into(),
        source_path: None,
        width: Some(4),
        height: Some(4),
    };
    session
        .submit_user_message_with_images("look".into(), vec![image])
        .await
        .unwrap();
    assert_eq!(wait_main_turn_end(&mut rx).await, TurnStop::Completed);

    let main = session.main_agent().unwrap();
    let (live, _) = main.transcript_tail(None, 32);
    assert!(matches!(&live[0].kind, TranscriptKind::User { text } if text == "look"));
    assert!(matches!(&live[1].kind, TranscriptKind::Images { .. }));
    main.transcript.lock().unwrap().retire(0, 0);
    let paged = store_page(&core, &id, None).await;
    for i in 0..2 {
        assert_eq!(paged[i].kind, live[i].kind);
        assert_eq!(paged[i].seq, live[i].seq);
    }
    assert_eq!(live[1].seq, live[0].seq + 1);
    // A client holding only the second cell still needs the first after eviction.
    let older = store_page(&core, &id, Some(live[1].seq)).await;
    assert_eq!(older, paged[..1]);
}

#[tokio::test]
async fn live_and_paged_assistant_tools_have_the_same_seqs() {
    let (core, mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    mock.push(MockResponse::ToolCalls {
        text: Some("checking".into()),
        calls: vec![
            ("missing_a".into(), serde_json::json!({})),
            ("missing_b".into(), serde_json::json!({})),
        ],
    });
    mock.push(MockResponse::Text("done".into()));
    session.submit_user_message("go".into()).await.unwrap();
    assert_eq!(wait_main_turn_end(&mut rx).await, TurnStop::Completed);

    let rows = |items: &[TranscriptItem]| {
        items
            .iter()
            .filter_map(|item| match &item.kind {
                TranscriptKind::Assistant { text, .. } => Some((item.seq, text.clone())),
                TranscriptKind::ToolCall { call_id, .. } => Some((item.seq, call_id.to_string())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let main = session.main_agent().unwrap();
    let live = rows(&main.transcript_tail(None, 32).0);
    assert_eq!(live.len(), 4);
    assert_eq!(live[0].1, "checking");
    assert_eq!(live[3].1, "done");
    main.transcript.lock().unwrap().retire(0, 0);
    assert_eq!(rows(&store_page(&core, &id, None).await), live);
    assert_eq!(live[1].0, live[0].0 + 1);
    assert_eq!(live[2].0, live[0].0 + 2);
}

#[tokio::test]
async fn new_session_pages_evicted_turns_for_two_readers() {
    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| cfg.session.history_page = 2).await;
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    let mut expected = Vec::new();
    let mut slow_reader = None;
    for i in 0..6 {
        let question = format!("q{i}");
        let answer = format!("a{i}");
        mock.push(MockResponse::Text(answer.clone()));
        session.submit_user_message(question.clone()).await.unwrap();
        assert_eq!(wait_main_turn_end(&mut rx).await, TurnStop::Completed);
        expected.extend([question, answer]);
        if i == 2 {
            slow_reader = session.snapshot().transcript.first().map(|item| item.seq);
        }
    }
    let main = AgentId::main();
    let (a, b) = tokio::join!(
        read_all(&core, &id, &main, 3),
        read_all(&core, &id, &main, 5)
    );
    assert_eq!(a, expected);
    assert_eq!(b, expected);
    // A client still holding q2 must not re-read q2..a5 after they roll out.
    let Reply::History { items, .. } = core
        .handle(
            &id,
            Request::GetHistory {
                agent: main,
                before_seq: slow_reader,
                limit: 20,
            },
        )
        .await
    else {
        panic!("no scrollback")
    };
    assert_eq!(items.len(), 4);
    assert!(
        matches!(&items.last().unwrap().kind, TranscriptKind::Assistant { text, .. } if text == "a1")
    );
}

#[tokio::test]
async fn restored_tail_cut_inside_a_message_pages_that_message_once() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|cfg| cfg.session.history_page = 1).await;
    let session = core.session(&id).unwrap();
    let main = AgentId::main();
    for (seq, msg) in [
        (0, Message::user("before")),
        (
            7,
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::Reasoning {
                        text: "thought".into(),
                        signature: None,
                    },
                    ContentBlock::Text {
                        text: "answer".into(),
                    },
                ],
            ),
        ),
        (11, Message::user("after")),
    ] {
        session
            .store
            .append_message(&id, &main, seq, &msg)
            .await
            .unwrap();
    }
    core.close_session(&id).await;
    core.open_session(Attach::Resume {
        session: id.clone(),
    })
    .await
    .unwrap();
    assert_eq!(
        read_all(&core, &id, &main, 2).await,
        ["before", "answer", "after"]
    );
}

fn card(session: &Session, i: usize) -> AgentInfo {
    AgentInfo {
        id: AgentId::new(format!("agt_{i:04}")),
        name: format!("worker-{i}"),
        parent: Some(AgentId::main()),
        kind: AgentKind::Sub,
        status: AgentStatus::Finished,
        ..session.main_agent().unwrap().info()
    }
}

async fn retired_child(session: &Session) -> AgentId {
    let info = card(session, 0);
    let id = info.id.clone();
    session
        .store
        .upsert_agent(&session.id, &info, None)
        .await
        .unwrap();
    let child = Arc::new(Agent::new(
        id.clone(),
        info,
        History::default(),
        ToolRegistry::new(),
        64,
        None,
    ));
    session
        .agents
        .write()
        .unwrap()
        .insert(id.clone(), child.clone());
    for i in 0..100 {
        let text = format!("m{i}");
        let seq = i * 3;
        session
            .store
            .append_message(&session.id, &id, seq, &Message::user(&text))
            .await
            .unwrap();
        let mut state = child.transcript.lock().unwrap();
        let item = TranscriptItem {
            seq: crate::transcript::store_item_seq(seq, 0),
            agent: id.clone(),
            ts_ms: i,
            kind: TranscriptKind::User { text },
        };
        state.upsert_message(item, seq);
    }
    crate::turn::lifecycle::retire_agent(&child);
    assert!(child.transcript.lock().unwrap().tail.len() <= 16);
    id
}

#[tokio::test]
async fn finished_child_pages_all_100_short_items() {
    let (core, _mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let child = retired_child(&session).await;
    assert_eq!(
        read_all(&core, &id, &child, 19).await,
        (0..100).map(|i| format!("m{i}")).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn reopened_child_pages_from_database_end() {
    let (core, _mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let child = retired_child(&session).await;
    core.close_session(&id).await;
    core.open_session(Attach::Resume {
        session: id.clone(),
    })
    .await
    .unwrap();
    assert_eq!(
        read_all(&core, &id, &child, 13).await,
        (0..100).map(|i| format!("m{i}")).collect::<Vec<_>>()
    );
}

async fn resume_cards(
    count: usize,
    report: &str,
) -> (Arc<Core>, SessionId, u64, tempfile::TempDir) {
    let (core, _mock, tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    for i in 0..count {
        let mut info = card(&session, i);
        info.summary = Some(report.to_owned());
        session
            .store
            .upsert_agent(&id, &info, Some("task"))
            .await
            .unwrap();
    }
    core.close_session(&id).await;
    let before = session.store.stats().enqueued;
    core.open_session(Attach::Resume {
        session: id.clone(),
    })
    .await
    .unwrap();
    let calls = session.store.stats().enqueued - before;
    (core, id, calls, tmp)
}

#[tokio::test]
async fn resume_writer_calls_do_not_scale_with_finished_cards() {
    let (_, _, baseline, _tmp) = resume_cards(0, "").await;
    let (core, id, calls, _tmp2) = resume_cards(64, "done").await;
    assert_eq!(calls, baseline);
    let session = core.session(&id).unwrap();
    assert_eq!(
        session
            .agent(&AgentId::new("agt_0063"))
            .unwrap()
            .prompt()
            .as_deref(),
        Some("task")
    );
    session.snapshot().validate().unwrap();
}

#[tokio::test]
async fn reconnect_with_700_multilingual_reports_fits_wire() {
    let (core, id, _, _tmp) = resume_cards(700, &"報告한글".repeat(1000)).await;
    let reply = core.handle(&id, Request::GetSnapshot).await;
    assert!(serde_json::to_vec(&reply).unwrap().len() < 8 * 1024 * 1024);
    let Reply::Snapshot(snapshot) = reply else {
        panic!("not a snapshot")
    };
    snapshot.validate().unwrap();
    assert!(snapshot.agents.iter().any(|a| a.id.is_main()));
    assert!(snapshot.agents.len() < 64, "byte budget binds before count");
    let mut seen: std::collections::HashSet<_> =
        snapshot.agents.into_iter().map(|a| a.id).collect();
    let mut cursor = snapshot.next_agent;
    while let Some(after) = cursor {
        let reply = core.handle(&id, Request::GetAgents { after }).await;
        let Reply::Agents { agents, next } = reply else {
            panic!("{reply:?}")
        };
        assert!(!agents.is_empty() && agents.len() <= 64);
        assert!(serde_json::to_vec(&agents).unwrap().len() <= 256 * 1024);
        for agent in agents {
            agent.validate().unwrap();
            assert!(agent.summary.as_deref().unwrap().starts_with("報告한글"));
            assert!(seen.insert(agent.id));
        }
        cursor = next;
    }
    assert_eq!(seen.len(), 701);
}

#[tokio::test]
async fn live_cards_precede_reports_even_when_live_agents_span_pages() {
    let (core, id, _, _tmp) = resume_cards(70, "done").await;
    let session = core.session(&id).unwrap();
    for i in 0..65 {
        session
            .agent(&AgentId::new(format!("agt_{i:04}")))
            .unwrap()
            .set_status(AgentStatus::Thinking, None);
    }
    let snapshot = session.snapshot();
    assert_eq!(snapshot.agents.len(), 64);
    assert!(snapshot.agents[0].id.is_main());
    assert!(snapshot.agents.iter().all(|card| card.status.is_live()));
    let after = snapshot.next_agent.unwrap();
    assert!(after.live);
    let Reply::Agents { agents, next } = core.handle(&id, Request::GetAgents { after }).await
    else {
        panic!("no second page")
    };
    assert!(next.is_none());
    assert_eq!(agents.len(), 7);
    assert_eq!(agents.iter().filter(|a| a.status.is_live()).count(), 2);
}

#[tokio::test]
async fn snapshot_window_chunks_tail_and_serves_contiguous_delta() {
    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| cfg.session.history_page = 50).await;
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    for i in 0..3 {
        mock.push(MockResponse::Text(format!("reply-{i}")));
        session
            .submit_user_message(format!("msg-{i}"))
            .await
            .unwrap();
        assert_eq!(wait_main_turn_end(&mut rx).await, TurnStop::Completed);
    }
    let full = session.snapshot();
    assert_eq!(full.transcript.len(), 6);
    assert!(!full.has_more_history);

    let chunk = session.snapshot_window(Some(2), None);
    assert_eq!(chunk.transcript.len(), 2);
    assert!(chunk.has_more_history);
    assert_eq!(chunk.transcript[0].seq, full.transcript[4].seq);
    assert_eq!(chunk.transcript[1].seq, full.transcript[5].seq);

    let anchor = full.transcript[3].seq;
    let delta = session.snapshot_window(Some(10), Some(anchor));
    assert_eq!(delta.transcript.len(), 3);
    assert!(delta.has_more_history);
    assert_eq!(delta.transcript[0].seq, anchor);
    assert_eq!(delta.transcript[2].seq, full.transcript[5].seq);

    // Missing anchor or delta larger than limit falls back to the latest `limit` items.
    let missing_anchor = session.snapshot_window(Some(2), Some(999_999));
    assert_eq!(missing_anchor.transcript.len(), 2);
    assert_eq!(missing_anchor.transcript[0].seq, full.transcript[4].seq);
    assert!(missing_anchor.has_more_history);

    let too_wide = session.snapshot_window(Some(2), Some(full.transcript[0].seq));
    assert_eq!(too_wide.transcript.len(), 2);
    assert_eq!(too_wide.transcript[0].seq, full.transcript[4].seq);
    assert!(too_wide.has_more_history);
}

#[tokio::test]
async fn history_before_filters_cancelled_and_avoids_false_has_more() {
    let (core, _mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let main_id = AgentId::main();
    let main = session.main_agent().unwrap();

    let mut hidden = Message::user("hidden-old");
    hidden.meta.hidden = true;
    session
        .store
        .append_message(&id, &main_id, 0, &hidden)
        .await
        .unwrap();
    session
        .store
        .append_user_message(
            &id,
            &main_id,
            1,
            "m-cancel-old",
            11,
            &Message::user("cancelled-old"),
        )
        .await
        .unwrap();
    session
        .store
        .mark_message_admission_terminal(&id, "m-cancel-old", Some("cancelled"), None)
        .await
        .unwrap();
    session
        .store
        .append_message(&id, &main_id, 2, &Message::user("visible-only"))
        .await
        .unwrap();
    session
        .store
        .append_user_message(
            &id,
            &main_id,
            3,
            "m-cancel-mid",
            22,
            &Message::user("cancelled-mid"),
        )
        .await
        .unwrap();
    session
        .store
        .mark_message_admission_terminal(&id, "m-cancel-mid", Some("interrupted"), None)
        .await
        .unwrap();
    session
        .store
        .append_message(&id, &main_id, 4, &Message::user("visible-new"))
        .await
        .unwrap();

    let (items, has_more) = main.history_before(&session.store, &id, None, 1, 5).await;
    assert_eq!(items.len(), 1);
    assert!(matches!(&items[0].kind, TranscriptKind::User { text } if text == "visible-new"));
    assert!(has_more);

    let (older, older_more) = main
        .history_before(&session.store, &id, Some(items[0].seq), 1, 5)
        .await;
    assert_eq!(older.len(), 1);
    assert!(matches!(&older[0].kind, TranscriptKind::User { text } if text == "visible-only"));
    assert!(!older_more, "only hidden and cancelled rows remain older");

    let (zero, zero_more) = main
        .history_before(&session.store, &id, Some(older[0].seq), 0, 5)
        .await;
    assert!(zero.is_empty());
    assert!(!zero_more);
}

#[tokio::test]
async fn load_messages_before_keeps_tool_use_and_tool_results_together() {
    let (core, _mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let main_id = AgentId::main();
    let main = session.main_agent().unwrap();

    let c1 = CallId::new("call_1");
    let c2 = CallId::new("call_2");
    for (seq, msg) in [
        (0, Message::user("start")),
        (
            1,
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::ToolUse {
                        id: c1.clone(),
                        name: "read".into(),
                        input: serde_json::json!({"path": "a"}),
                    },
                    ContentBlock::ToolUse {
                        id: c2.clone(),
                        name: "read".into(),
                        input: serde_json::json!({"path": "b"}),
                    },
                ],
            ),
        ),
        (2, Message::tool_result(c1, "alpha", false)),
        (3, Message::tool_result(c2, "beta", true)),
        (4, Message::assistant_text("done")),
    ] {
        session
            .store
            .append_message(&id, &main_id, seq, &msg)
            .await
            .unwrap();
    }

    // Limit 2 lands on seqs [3, 4]; backward extension must pull seqs 1 and 2 too.
    let raw = session
        .store
        .load_messages_before(&id, &main_id, Some(5), 2)
        .await
        .unwrap();
    let seqs: Vec<u64> = raw.iter().map(|r| r.seq).collect();
    assert_eq!(seqs, vec![1, 2, 3, 4]);

    let (items, has_more) = main.history_before(&session.store, &id, None, 2, 5).await;
    assert!(has_more);
    assert!(items.iter().any(|item| matches!(
        &item.kind,
        TranscriptKind::ToolCall { status: pled_harness_types::ToolStatus::Ok, preview, .. }
            if preview == "alpha"
    )));
    assert!(items.iter().any(|item| matches!(
        &item.kind,
        TranscriptKind::ToolCall { status: pled_harness_types::ToolStatus::Error, preview, .. }
            if preview == "beta"
    )));
}

#[tokio::test]
async fn record_usage_populates_route_for_regular_turns() {
    let (core, _mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let route = ModelRoute::new("mock", "custom-turn-route");
    main.info.write().unwrap().model = route.clone();

    let usage = pled_harness_types::Usage {
        input_tokens: 42,
        output_tokens: 8,
        ..Default::default()
    };
    session
        .record_usage(&main.id(), &TurnId::generate(), 1, usage, 42)
        .await
        .unwrap();

    // Even after changing the agent's model, the persisted `usage.route` keeps the turn's route.
    main.info.write().unwrap().model = ModelRoute::new("mock", "later-model");
    let breakdown = session
        .store
        .usage_breakdown(
            pled_harness_types::UsagePeriod::AllTime,
            pled_harness_types::now_ms(),
        )
        .await
        .unwrap();
    assert!(
        breakdown
            .models
            .iter()
            .any(|m| m.route == route.to_string()),
        "expected {} in {:?}",
        route,
        breakdown.models
    );
}
