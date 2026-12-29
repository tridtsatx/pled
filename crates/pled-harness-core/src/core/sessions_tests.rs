use std::path::{Path, PathBuf};
use std::sync::Arc;

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::MockProvider;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{
    AgentId, Attach, Config, Event, Message, ModelRoute, Reply, Request, SessionId, TaskId,
    TaskInfo, TaskStatus,
};

use crate::core::{Core, CoreDeps};

async fn setup() -> (Arc<Core>, tempfile::TempDir) {
    let temp_dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let tasks = TaskManager::new(temp_dir.path().to_path_buf(), Default::default());
    let mock = Arc::new(MockProvider::new("mock"));
    let mut reg = ProviderRegistry::empty();
    reg.insert(mock);
    reg.set_default_route(Some(ModelRoute::new("mock", "mock-model")));
    let mut config = Config::default();
    config.provider.default = Some("mock/mock-model".to_string());
    let paths = Paths::under(temp_dir.path());
    let deps = CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(config),
        paths,
        providers: Arc::new(reg),
        tools: ToolRegistry::new(),
        tasks,
        mcp: McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store,
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    (Core::new(deps).await, temp_dir)
}

async fn open(core: &Core, cwd: &Path) -> SessionId {
    core.open_session(Attach::New {
        cwd: cwd.to_path_buf(),
        model: Some(ModelRoute::new("mock", "mock-model")),
        effort: None,
        mode: None,
        profile: None,
        max_turns: None,
        max_budget_usd: None,
    })
    .await
    .unwrap()
}

async fn global(core: &Core, req: Request) -> Reply {
    core.handle_global(&req).await.expect("a global request")
}

fn finished_task(id: &str, session: &SessionId, spool: PathBuf) -> TaskInfo {
    TaskInfo {
        id: TaskId::new(id),
        session: session.clone(),
        owner: AgentId::main(),
        label: "build".into(),
        command: "true".into(),
        cwd: PathBuf::from("/w"),
        status: TaskStatus::Completed,
        backgrounded: true,
        exit_code: Some(0),
        started_at_ms: 1,
        ended_at_ms: Some(2),
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: spool,
        output_bytes: 6,
        acked: true,
        timed_out: false,
    }
}

#[tokio::test]
async fn delete_refuses_an_attached_session_then_removes_rows_and_spools() {
    let (core, tmp) = setup().await;
    let doomed = open(&core, tmp.path()).await;
    let kept = open(&core, tmp.path()).await;
    let spool = tmp.path().join("tsk_doomed1.out");
    std::fs::write(&spool, b"output").unwrap();
    let store = &core.deps.store;
    store
        .upsert_task(&finished_task("tsk_doomed1", &doomed, spool.clone()))
        .await
        .unwrap();
    store
        .append_message(&doomed, &AgentId::main(), 0, &Message::user("shared word"))
        .await
        .unwrap();
    store
        .append_message(&kept, &AgentId::main(), 0, &Message::user("shared word"))
        .await
        .unwrap();

    let lease = core.attach_lease(&doomed).await.unwrap();
    let refused = global(
        &core,
        Request::DeleteSession {
            session: doomed.clone(),
        },
    )
    .await;
    assert!(
        matches!(&refused, Reply::Error { message } if message.contains("open in a client")),
        "{refused:?}"
    );
    assert!(store.get_session(&doomed).await.unwrap().is_some());

    core.release_lease(&lease);
    let deleted = global(
        &core,
        Request::DeleteSession {
            session: doomed.clone(),
        },
    )
    .await;
    assert_eq!(
        deleted,
        Reply::SessionDeleted {
            session: doomed.clone()
        }
    );
    assert!(core.session(&doomed).is_none(), "unloaded from memory");
    assert!(store.get_session(&doomed).await.unwrap().is_none());
    assert!(store.list_tasks(&doomed).await.unwrap().is_empty());
    assert!(!spool.exists(), "the task spool went with it");

    // The other session is untouched, history and all.
    assert!(store.get_session(&kept).await.unwrap().is_some());
    let hits = store.search_sessions("shared", None, 0).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].meta.id, kept);

    let again = global(&core, Request::DeleteSession { session: doomed }).await;
    assert!(matches!(again, Reply::Error { .. }), "{again:?}");
}

#[tokio::test]
async fn cancelled_delete_finishes_spool_cleanup_under_the_lifecycle_lock() {
    let (core, tmp) = setup().await;
    let id = open(&core, tmp.path()).await;
    let store = &core.deps.store;
    let spool = tmp.path().join("tsk_cancel.out");
    std::fs::write(&spool, b"output").unwrap();
    store
        .upsert_task(&finished_task("tsk_cancel", &id, spool.clone()))
        .await
        .unwrap();
    store
        .append_message(&id, &AgentId::main(), 0, &Message::user("delete me"))
        .await
        .unwrap();
    let (deleting, resume) = store.pause_message_purge().await.unwrap();
    let request = Request::DeleteSession {
        session: id.clone(),
    };
    tokio::select! {
        result = deleting => result.unwrap(),
        reply = core.handle_global(&request) => panic!("delete returned early: {reply:?}"),
    }
    let lock = core.session_lock(&id);
    let held = lock.try_lock().is_err();
    resume.send(()).unwrap();
    assert!(store.get_session(&id).await.unwrap().is_none());
    drop(lock.lock().await);
    assert!(!spool.exists(), "committed deletion left its spool behind");
    assert!(held, "an attach could race the uncommitted delete");
}

#[tokio::test]
async fn rename_updates_memory_store_and_attached_clients_without_reordering() {
    let (core, tmp) = setup().await;
    let id = open(&core, tmp.path()).await;
    let before = core.session(&id).unwrap().meta();
    let mut events = core.subscribe(&id).unwrap();

    let reply = global(
        &core,
        Request::RenameSession {
            session: id.clone(),
            name: Some("  socket race  ".into()),
        },
    )
    .await;
    let Reply::SessionRenamed { meta } = reply else {
        panic!("{reply:?}");
    };
    assert_eq!(meta.name.as_deref(), Some("socket race"));
    assert_eq!(meta.updated_at_ms, before.updated_at_ms);
    assert_eq!(core.session(&id).unwrap().meta().name, meta.name);
    let stored = core.deps.store.get_session(&id).await.unwrap().unwrap();
    assert_eq!(stored.name, meta.name);
    let (_, event) = events.recv().await.unwrap();
    assert_eq!(event, Event::SessionUpdated(meta));

    // Blank goes back to the first-prompt title; a control char is refused.
    let cleared = global(
        &core,
        Request::RenameSession {
            session: id.clone(),
            name: Some("   ".into()),
        },
    )
    .await;
    assert!(matches!(cleared, Reply::SessionRenamed { meta } if meta.name.is_none()));
    let torn = global(
        &core,
        Request::RenameSession {
            session: id,
            name: Some("a\nb".into()),
        },
    )
    .await;
    assert!(matches!(torn, Reply::Error { .. }), "{torn:?}");
}

#[tokio::test]
async fn list_pages_by_cursor_within_a_cwd_and_echoes_the_scope() {
    let (core, tmp) = setup().await;
    let here = tmp.path().join("here");
    let there = tmp.path().join("there");
    for _ in 0..3 {
        open(&core, &here).await;
    }
    open(&core, &there).await;

    let first = global(
        &core,
        Request::ListSessions {
            limit: 2,
            cwd: Some(here.clone()),
            before: None,
        },
    )
    .await;
    let Reply::Sessions {
        sessions,
        cwd,
        before,
        next,
    } = first
    else {
        panic!("{first:?}");
    };
    assert_eq!(sessions.len(), 2);
    assert_eq!(cwd.as_deref(), Some(here.as_path()));
    assert!(before.is_none());
    let cursor = next.expect("a third session waits");

    let second = global(
        &core,
        Request::ListSessions {
            limit: 2,
            cwd: Some(here.clone()),
            before: Some(cursor.clone()),
        },
    )
    .await;
    let Reply::Sessions {
        sessions: rest,
        before,
        next,
        ..
    } = second
    else {
        panic!("{second:?}");
    };
    assert_eq!(rest.len(), 1);
    assert_eq!(before, Some(cursor));
    assert!(next.is_none());
    assert!(rest.iter().chain(&sessions).all(|s| s.cwd == here));
}

#[tokio::test]
async fn archive_hides_a_session_from_the_list_and_unarchive_brings_it_back() {
    let (core, tmp) = setup().await;
    let id = open(&core, &tmp.path().join("p")).await;
    let list = |core: Arc<Core>| async move {
        match global(
            &core,
            Request::ListSessions {
                limit: 10,
                cwd: None,
                before: None,
            },
        )
        .await
        {
            Reply::Sessions { sessions, .. } => sessions.len(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(list(core.clone()).await, 1);

    let archived = global(
        &core,
        Request::ArchiveSession {
            session: id.clone(),
            archived: true,
        },
    )
    .await;
    assert!(
        matches!(archived, Reply::SessionArchived { ref meta } if meta.id == id),
        "{archived:?}"
    );
    assert_eq!(list(core.clone()).await, 0);

    global(
        &core,
        Request::ArchiveSession {
            session: id.clone(),
            archived: false,
        },
    )
    .await;
    assert_eq!(list(core.clone()).await, 1);

    let missing = global(
        &core,
        Request::ArchiveSession {
            session: SessionId::new("ses_none"),
            archived: true,
        },
    )
    .await;
    assert!(matches!(missing, Reply::Error { .. }), "{missing:?}");
}

#[tokio::test]
async fn a_pin_is_stored_reported_and_survives_a_rename_of_the_open_session() {
    let (core, tmp) = setup().await;
    let id = open(&core, &tmp.path().join("p")).await;

    let pinned = global(
        &core,
        Request::PinSession {
            session: id.clone(),
            pinned: true,
        },
    )
    .await;
    assert!(
        matches!(pinned, Reply::SessionPinned { ref meta } if meta.id == id && meta.pinned),
        "{pinned:?}"
    );
    // The open session's in-memory header follows, so a rename's reply keeps the pin.
    let renamed = global(
        &core,
        Request::RenameSession {
            session: id.clone(),
            name: Some("kept".into()),
        },
    )
    .await;
    assert!(
        matches!(renamed, Reply::SessionRenamed { ref meta } if meta.pinned),
        "{renamed:?}"
    );
    let listed = global(
        &core,
        Request::ListSessions {
            limit: 10,
            cwd: None,
            before: None,
        },
    )
    .await;
    assert!(
        matches!(listed, Reply::Sessions { ref sessions, .. } if sessions[0].pinned),
        "{listed:?}"
    );

    let missing = global(
        &core,
        Request::PinSession {
            session: SessionId::new("ses_none"),
            pinned: true,
        },
    )
    .await;
    assert!(matches!(missing, Reply::Error { .. }), "{missing:?}");
}

#[tokio::test]
async fn a_bulk_request_goes_through_for_each_session_and_reports_the_refusals() {
    use pled_harness_types::{BulkSessionOp, MAX_BULK_SESSIONS};

    let (core, tmp) = setup().await;
    let a = open(&core, &tmp.path().join("p")).await;
    let b = open(&core, &tmp.path().join("p")).await;
    let open_one = open(&core, &tmp.path().join("p")).await;
    let _lease = core.attach_lease(&open_one).await.unwrap();
    let ghost = SessionId::new("ses_ghost");
    const { assert!(MAX_BULK_SESSIONS >= 4) };

    // Delete: the attached one and the missing one refuse; a repeated id is done once.
    let reply = global(
        &core,
        Request::BulkSessions {
            sessions: vec![
                a.clone(),
                b.clone(),
                a.clone(),
                open_one.clone(),
                ghost.clone(),
            ],
            op: BulkSessionOp::Delete,
        },
    )
    .await;
    let Reply::SessionsBulk { op, done, failed } = reply else {
        panic!("{reply:?}");
    };
    assert_eq!(op, BulkSessionOp::Delete);
    assert_eq!(done, [a.clone(), b.clone()]);
    let failed_ids: Vec<&SessionId> = failed.iter().map(|f| &f.session).collect();
    assert_eq!(failed_ids, [&open_one, &ghost]);
    assert!(failed.iter().all(|f| !f.message.is_empty()));
    assert!(core.deps.store.get_session(&a).await.unwrap().is_none());

    // Archive hides what it names from the list.
    let reply = global(
        &core,
        Request::BulkSessions {
            sessions: vec![open_one.clone()],
            op: BulkSessionOp::Archive,
        },
    )
    .await;
    assert!(
        matches!(reply, Reply::SessionsBulk { ref done, ref failed, .. } if done.len() == 1 && failed.is_empty()),
        "{reply:?}"
    );
    let listed = global(
        &core,
        Request::ListSessions {
            limit: 10,
            cwd: None,
            before: None,
        },
    )
    .await;
    assert!(
        matches!(listed, Reply::Sessions { ref sessions, .. } if sessions.is_empty()),
        "{listed:?}"
    );
}

/// The chat of a resumed session still shows what a compaction folded away.
#[tokio::test]
async fn a_resumed_compacted_session_shows_its_whole_conversation() {
    let (core, tmp) = setup().await;
    let id = open(&core, &tmp.path().join("p")).await;
    let store = &core.deps.store;
    for seq in 0..6u64 {
        let message = if seq % 2 == 0 {
            Message::user(format!("question {seq}"))
        } else {
            Message::assistant_text(format!("answer {seq}"))
        };
        store
            .append_message(&id, &AgentId::main(), seq, &message)
            .await
            .unwrap();
    }
    store
        .record_compaction(
            &id,
            &AgentId::main(),
            pled_harness_store::CompactionRecord {
                summary: Some("summary".into()),
                upto_seq: 3,
                method: "summary".into(),
                tokens_before: 10,
                tokens_after: 5,
            },
        )
        .await
        .unwrap();
    // Out of memory: the next attach hydrates from the store.
    core.close_session(&id).await;

    let resumed = core
        .open_session(Attach::Resume {
            session: id.clone(),
        })
        .await
        .unwrap();
    let snapshot = core.session(&resumed).unwrap().snapshot();
    let text = format!("{:?}", snapshot.transcript);
    for needle in [
        "question 0",
        "answer 1",
        "question 2",
        "answer 3",
        "question 4",
        "answer 5",
    ] {
        assert!(text.contains(needle), "{needle} missing from {text}");
    }
}

/// The title task holds its own handle on the session: a title generated
/// while the session was being deleted must not upsert the row back.
#[tokio::test]
async fn a_title_landing_after_delete_does_not_bring_the_session_back() {
    let (core, tmp) = setup().await;
    let id = open(&core, tmp.path()).await;
    let pending_title = core.session(&id).unwrap();

    let deleted = global(
        &core,
        Request::DeleteSession {
            session: id.clone(),
        },
    )
    .await;
    assert_eq!(
        deleted,
        Reply::SessionDeleted {
            session: id.clone()
        }
    );
    crate::naming::apply_title(&pending_title, "late title".into()).await;

    assert!(core.deps.store.get_session(&id).await.unwrap().is_none());
    let listed = global(
        &core,
        Request::ListSessions {
            limit: 0,
            cwd: None,
            before: None,
        },
    )
    .await;
    assert!(matches!(listed, Reply::Sessions { sessions, .. } if sessions.is_empty()));
    assert!(
        !core.session_locks.read().unwrap().contains_key(&id),
        "a deleted id keeps no lifecycle lock"
    );
}

#[tokio::test]
async fn a_rename_wins_over_a_title_generated_meanwhile() {
    let (core, tmp) = setup().await;
    let id = open(&core, tmp.path()).await;
    let session = core.session(&id).unwrap();
    global(
        &core,
        Request::RenameSession {
            session: id.clone(),
            name: Some("mine".into()),
        },
    )
    .await;
    crate::naming::apply_title(&session, "generated".into()).await;
    assert_eq!(session.meta().name.as_deref(), Some("mine"));
    let stored = core.deps.store.get_session(&id).await.unwrap().unwrap();
    assert_eq!(stored.name.as_deref(), Some("mine"));

    // An unnamed session takes the title in the store and in memory.
    let fresh = open(&core, tmp.path()).await;
    let fresh_session = core.session(&fresh).unwrap();
    crate::naming::apply_title(&fresh_session, "generated".into()).await;
    assert_eq!(fresh_session.meta().name.as_deref(), Some("generated"));
    let stored = core.deps.store.get_session(&fresh).await.unwrap().unwrap();
    assert_eq!(stored.name.as_deref(), Some("generated"));
}

#[tokio::test]
async fn search_answers_short_queries_empty_and_never_with_an_error() {
    let (core, _tmp) = setup().await;
    let reply = global(
        &core,
        Request::SearchSessions {
            query: "ab".into(),
            limit: 0,
            cwd: None,
        },
    )
    .await;
    assert_eq!(
        reply,
        Reply::SessionSearch {
            query: "ab".into(),
            cwd: None,
            hits: Vec::new(),
            failed: None,
        }
    );
}

#[tokio::test]
async fn clone_session_supports_full_inclusive_exclusive_and_rejects_live_only_items() {
    let (core, tmp) = setup().await;
    let src = open(&core, &tmp.path().join("proj")).await;
    let store = &core.deps.store;
    let messages = [
        (0u64, Message::user("first question")),
        (1, Message::assistant_text("first answer")),
        (2, Message::user("second question")),
        (3, Message::assistant_text("second answer")),
    ];
    for (seq, msg) in &messages {
        store
            .append_message(&src, &AgentId::main(), *seq, msg)
            .await
            .unwrap();
    }

    // Full clone copies all messages with parent_session set and branched_from_seq None.
    let full = global(
        &core,
        Request::CloneSession {
            session: src.clone(),
            upto_item_seq: None,
            exclusive: false,
            name: Some("  Full Clone  ".into()),
        },
    )
    .await;
    let Reply::SessionCloned { meta: full_meta } = full else {
        panic!("{full:?}");
    };
    assert_ne!(full_meta.id, src);
    assert_eq!(full_meta.parent_session.as_ref(), Some(&src));
    assert_eq!(full_meta.branched_from_seq, None);
    assert_eq!(full_meta.name.as_deref(), Some("Full Clone"));
    let full_msgs = store
        .load_messages(&full_meta.id, &AgentId::main())
        .await
        .unwrap();
    assert_eq!(full_msgs.len(), 4);

    // Inclusive branch via encoded store_item_seq keeps messages <= seq 1.
    let inclusive = global(
        &core,
        Request::CloneSession {
            session: src.clone(),
            upto_item_seq: Some(crate::transcript::store_item_seq(1, 0)),
            exclusive: false,
            name: None,
        },
    )
    .await;
    let Reply::SessionCloned { meta: inc_meta } = inclusive else {
        panic!("{inclusive:?}");
    };
    assert_eq!(inc_meta.parent_session.as_ref(), Some(&src));
    assert_eq!(inc_meta.branched_from_seq, Some(1));
    let inc_msgs = store
        .load_messages(&inc_meta.id, &AgentId::main())
        .await
        .unwrap();
    assert_eq!(inc_msgs.len(), 2);

    // Exclusive branch via encoded store_item_seq keeps messages < seq 2 (i.e. seq 0, 1).
    let exclusive = global(
        &core,
        Request::CloneSession {
            session: src.clone(),
            upto_item_seq: Some(crate::transcript::store_item_seq(2, 0)),
            exclusive: true,
            name: Some("before second".into()),
        },
    )
    .await;
    let Reply::SessionCloned { meta: exc_meta } = exclusive else {
        panic!("{exclusive:?}");
    };
    assert_eq!(exc_meta.parent_session.as_ref(), Some(&src));
    assert_eq!(exc_meta.branched_from_seq, Some(1));
    assert_eq!(exc_meta.name.as_deref(), Some("before second"));
    let exc_msgs = store
        .load_messages(&exc_meta.id, &AgentId::main())
        .await
        .unwrap();
    assert_eq!(exc_msgs.len(), 2);

    // Live-only item seqs (below base, gap slot, client id) are rejected cleanly.
    for live_seq in [
        42u64,
        crate::transcript::HISTORY_ITEM_BASE,
        crate::transcript::HISTORY_ITEM_BASE + 2 * (1 << 16),
        (1u64 << 63) | (1 << 16),
    ] {
        let refused = global(
            &core,
            Request::CloneSession {
                session: src.clone(),
                upto_item_seq: Some(live_seq),
                exclusive: false,
                name: None,
            },
        )
        .await;
        assert!(
            matches!(&refused, Reply::Error { message } if message.contains("live-only")),
            "expected live-only error for {live_seq}, got {refused:?}"
        );
    }

    // RemoteStartLocalPairing falls back to the explicit daemon-only error.
    let pairing = global(&core, Request::RemoteStartLocalPairing).await;
    assert_eq!(
        pairing,
        Reply::Error {
            message: "remote_start_local_pairing is handled by the daemon".into(),
        }
    );
}
