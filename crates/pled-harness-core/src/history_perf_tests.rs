use std::hint::black_box;
use std::time::Instant;

use super::*;
use crate::agent::History;
use crate::analyze::RequestAttribution;

fn exchange(i: usize) -> [Message; 4] {
    let id = CallId::new(format!("read_{i}"));
    [
        Message::user(format!("Inspect the implementation of module {i}.")),
        Message::new(
            Role::Assistant,
            vec![ContentBlock::ToolUse {
                id: id.clone(),
                name: "read".into(),
                input: serde_json::json!({"path": format!("src/module_{i}.rs"), "limit": 64}),
            }],
        ),
        Message::tool_result(
            id,
            "    let value = entries.get(key)?; // значение\n".repeat(48),
            false,
        ),
        Message::assistant_text("The lookup returns None when the key is missing."),
    ]
}

fn measure_attribution(history: &mut History) {
    // Time only attribution, not the wire assembly the provider already needs.
    let _ = history.for_request();
    let start = Instant::now();
    for _ in 0..100 {
        let counts = black_box(&mut *history).attribution_counts();
        black_box(RequestAttribution::from_counts("", "", &[], counts));
    }
    eprintln!("attribution (100 requests): {:?}", start.elapsed());
}

// cargo test -p pled-harness-core --lib long_history_cost -- --ignored --nocapture
#[tokio::test]
#[ignore = "writes 20k messages and their FTS entries to a temporary SQLite file"]
async fn long_history_cost() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(&tmp.path().join("history.db")).unwrap();
    let mock = Arc::new(MockProvider::new("mock"));
    let core = build_test_core(store.clone(), &tmp, mock.clone()).await;
    let id = core
        .open_session(Attach::New {
            cwd: tmp.path().into(),
            model: None,
            effort: None,
            mode: None,
        })
        .await
        .unwrap();
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let mut history = History::default();
    for i in 0..1250 {
        for message in exchange(i) {
            history.push(message);
        }
    }
    let seed = pled_harness_store::SpawnHistory {
        rows: history.rows(),
        ..Default::default()
    };
    assert!(
        store
            .create_agent_with_history(&id, &main.info(), None, &[], seed)
            .await
            .unwrap()
    );
    measure_attribution(&mut history);
    *main.history.lock().unwrap() = history;

    let mut elapsed = Duration::ZERO;
    let mut written = 0;
    let mut children = Vec::new();
    for i in 0..3 {
        mock.push(gated("working", &Arc::new(tokio::sync::Semaphore::new(0))));
        let mut spec = sub_spec(&format!("fork-{i}"));
        spec.fork = true;
        let start = Instant::now();
        let child = session.spawn_agent(spec).await.unwrap();
        elapsed += start.elapsed();
        session.stop_agent(&child).await.unwrap();
        let rows = store.load_messages(&id, &child).await.unwrap();
        assert_eq!(rows.len(), 5001);
        assert_eq!(rows[5000].message.text(), "work");
        written += rows.len();
        children.push(child);
    }
    eprintln!("3 forks: {elapsed:?}, {written} message rows");
    core.close_session(&id).await;
    drop(main);
    drop(session);
    let start = Instant::now();
    core.open_session(Attach::Resume {
        session: id.clone(),
    })
    .await
    .unwrap();
    eprintln!("resume: {:?}", start.elapsed());
    let resumed = core.session(&id).unwrap();
    let main = resumed.main_agent().unwrap();
    assert_eq!(main.history.lock().unwrap().next_seq, 5000);
    for child in children {
        let agent = resumed.agent(&child).unwrap();
        assert_eq!(agent.history.lock().unwrap().next_seq, 5001);
    }
}

fn check_attribution(history: &mut History) -> RequestAttribution {
    let wire = history.for_request();
    let actual = RequestAttribution::from_counts("", "", &[], history.attribution_counts());
    assert_eq!(actual, RequestAttribution::from_request("", "", &[], &wire));
    actual
}

#[tokio::test]
async fn attribution_and_fork_see_live_cuts_and_compaction() {
    let (core, _mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    let seed = {
        let mut history = main.history.lock().unwrap();
        for i in 0..4 {
            for message in exchange(i) {
                history.push(message);
            }
            check_attribution(&mut history);
        }
        pled_harness_store::SpawnHistory {
            rows: history.rows(),
            ..Default::default()
        }
    };
    assert!(
        session
            .store
            .create_agent_with_history(&id, &main.info(), None, &[], seed)
            .await
            .unwrap()
    );
    let targets = [CallId::new("read_0")].into_iter().collect();
    let cut = crate::context_breakdown::stub_results(&session, &main, &targets).await;
    assert_eq!(cut.results, 1);
    let stub = {
        let mut history = main.history.lock().unwrap();
        check_attribution(&mut history);
        history.messages[2].clone()
    };
    let mut spec = sub_spec("after-cut");
    spec.fork = true;
    let child = session.spawn_agent(spec).await.unwrap();
    session.stop_agent(&child).await.unwrap();
    let rows = session.store.load_messages(&id, &child).await.unwrap();
    assert_eq!(&rows[2].message, stub.as_ref());

    session.meta.write().unwrap().zdr = true;
    assert!(crate::compaction::compact(&session, &main).await.unwrap());
    let mut history = main.history.lock().unwrap();
    assert!(history.summary.is_some());
    check_attribution(&mut history);
    history.clear();
    history.push(Message::user("abcd"));
    let after_clear = check_attribution(&mut history);
    assert_eq!(after_clear.categories.history, 1);
    assert_eq!(after_clear.categories.tool_results, 0);
}

#[test]
fn attribution_tracks_repaired_pairs_late_inserts_and_withdrawals() {
    let mut history = History::default();
    let [user, call, result, reply] = exchange(0);
    let delayed = history.reserve(user);
    history.push(call);
    check_attribution(&mut history);
    history.push(result);
    check_attribution(&mut history);
    history.push(reply);
    check_attribution(&mut history);
    history.commit_reserved(&delayed);
    check_attribution(&mut history);
    let (seq, _) = history.push(Message::user("unsent"));
    // CLI accounting sees the message but does not advance the sent watermark.
    let _ = history.attribution_counts();
    history.withdraw(&[seq].into_iter().collect(), &Default::default());
    check_attribution(&mut history);
}

#[tokio::test]
async fn fork_excludes_withdrawn_rows_still_in_sqlite() {
    let (core, _mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    for text in ["first", "withdrawn", "last"] {
        let (seq, msg) = main.history.lock().unwrap().push(Message::user(text));
        session
            .append_agent_message(&main, seq, &msg)
            .await
            .unwrap();
    }
    main.history
        .lock()
        .unwrap()
        .withdraw(&[1].into_iter().collect(), &Default::default());
    let mut spec = sub_spec("sparse");
    spec.fork = true;
    let child = session.spawn_agent(spec).await.unwrap();
    session.stop_agent(&child).await.unwrap();
    let rows = session.store.load_messages(&id, &child).await.unwrap();
    let texts: Vec<_> = rows.iter().map(|row| row.message.text()).collect();
    assert_eq!(texts, ["first", "last", "work"]);
    assert_eq!(rows[1].seq, 2);
}

#[tokio::test]
async fn fork_keeps_the_compaction_boundary_on_resume() {
    let (core, _mock, _tmp, id) = setup_test_session().await;
    let session = core.session(&id).unwrap();
    let main = session.main_agent().unwrap();
    {
        let mut history = main.history.lock().unwrap();
        history.summary = Some("earlier work".into());
        history.summary_upto = 7;
        history.next_seq = 8;
        history.push(Message::user("not flushed yet"));
    }
    let mut spec = sub_spec("fork");
    spec.fork = true;
    let child = session.spawn_agent(spec).await.unwrap();
    session.stop_agent(&child).await.unwrap();
    core.close_session(&id).await;
    core.open_session(Attach::Resume {
        session: id.clone(),
    })
    .await
    .unwrap();
    let agent = core.session(&id).unwrap().agent(&child).unwrap();
    let history = agent.history.lock().unwrap();
    assert_eq!(history.summary.as_deref(), Some("earlier work"));
    assert_eq!(history.summary_upto, 7);
    assert_eq!(history.messages[0].text(), "not flushed yet");
    assert_eq!(history.messages[1].text(), "work");
}
