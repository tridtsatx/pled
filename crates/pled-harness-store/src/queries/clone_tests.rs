//! Tests for schema v24 lineage columns and `clone_session` invariants.

use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, CallId, ClientId, ContentBlock, CronJob, CronJobId,
    CronSchedule, Effort, FusionPick, Message, Mode, ModelRoute, NAME_MAX_CHARS, Plan, PlanItem,
    PlanStatus, Role, SessionId, SessionMeta, TaskId, TaskInfo, TaskStatus, Usage,
};
use rusqlite::{Connection, params};

use crate::queries::tool_inspection::{load_tool_inspection, save_tool_inspection};
use crate::schema::{SCHEMA_VERSION, migrate, schema_version};
use crate::{ExternalSessionRef, MessageAdmissionResult, Store, StoreError, ToolInspectionRecord};

fn session_meta(id: &str, name: Option<&str>) -> SessionMeta {
    SessionMeta {
        name: name.map(str::to_string),
        git_branch: Some("feat/clone".into()),
        created_at_ms: 100,
        updated_at_ms: 200,
        effort: Effort::High,
        mode: Mode::Plan,
        first_prompt: Some("initial prompt text".into()),
        zdr: true,
        pinned: true,
        fusion: Some(FusionPick {
            lead: ModelRoute::new("devin", "claude-opus-5"),
            sidekick: ModelRoute::new("devin", "swe-2"),
        }),
        attached: vec!["/srv/secret.txt".into()],
        ..SessionMeta::new(
            SessionId::new(id),
            std::path::PathBuf::from("/work/repo"),
            ModelRoute::new("mock", "m1"),
        )
    }
}

fn agent_info(id: AgentId, kind: AgentKind) -> AgentInfo {
    AgentInfo {
        id,
        name: "worker".into(),
        kind,
        status: AgentStatus::RunningTool,
        activity: Some("running cargo test".into()),
        parent: None,
        started_at_ms: 55,
        finished_at_ms: Some(99),
        tokens_in: 1200,
        tokens_out: 340,
        model: ModelRoute::new("mock", "m1"),
        effort: Effort::High,
        summary: Some("done summary".into()),
        error: Some("transient error".into()),
    }
}

fn sample_plan() -> Plan {
    Plan {
        version: 4,
        items: vec![PlanItem {
            id: "p1".into(),
            content: "clone sessions cleanly".into(),
            status: PlanStatus::Active,
            progress: None,
        }],
    }
}

fn sample_inspection(
    session: &SessionId,
    agent: &AgentId,
    call_id: &str,
    output_task: Option<&str>,
) -> ToolInspectionRecord {
    ToolInspectionRecord {
        session: session.clone(),
        agent: agent.clone(),
        call_id: CallId::new(call_id),
        name: "bash".into(),
        arguments_json: r#"{"cmd":"echo hi"}"#.into(),
        arguments_truncated: false,
        result: Some("hi".into()),
        is_error: false,
        result_truncated: false,
        images_json: "[]".into(),
        patches_json: "[]".into(),
        truncated: false,
        output_task: output_task.map(TaskId::new),
        created_at_ms: 123,
    }
}

fn sample_task(id: &str, session: &SessionId) -> TaskInfo {
    TaskInfo {
        id: TaskId::new(id),
        session: session.clone(),
        owner: AgentId::main(),
        label: id.into(),
        command: "sleep 1".into(),
        cwd: std::path::PathBuf::from("/work/repo"),
        status: TaskStatus::Completed,
        backgrounded: true,
        exit_code: Some(0),
        started_at_ms: 10,
        ended_at_ms: Some(20),
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: std::path::PathBuf::from("/tmp/out"),
        output_bytes: 2,
        acked: false,
        timed_out: false,
    }
}

fn tool_use_msg(calls: &[(&str, &str)]) -> Message {
    Message::new(
        Role::Assistant,
        calls
            .iter()
            .map(|(id, name)| ContentBlock::ToolUse {
                id: CallId::new(*id),
                name: (*name).into(),
                input: serde_json::json!({}),
            })
            .collect(),
    )
}

fn count_rows(conn: &Connection, table: &str, session: &SessionId) -> i64 {
    conn.query_row(
        &format!("SELECT COUNT(*) FROM {table} WHERE session_id = ?1;"),
        params![session.as_str()],
        |row| row.get(0),
    )
    .unwrap()
}

fn texts(rows: &[crate::MessageRow]) -> Vec<String> {
    rows.iter().map(|r| r.message.text()).collect()
}

async fn seed_rich_session(store: &Store, source: &SessionId) {
    let main = AgentId::main();
    let sub = AgentId::new("agt_sub");
    store
        .upsert_session(&session_meta(source.as_str(), Some("Alpha")))
        .await
        .unwrap();
    store.set_session_archived(source, true).await.unwrap();
    store.set_session_pinned(source, true).await.unwrap();

    let mut main_info = agent_info(main.clone(), AgentKind::Main);
    main_info.name = "main".into();
    store
        .upsert_agent(source, &main_info, Some("root"))
        .await
        .unwrap();
    store
        .set_agent_stopped_by(source, &main, Some("user"))
        .await
        .unwrap();
    store
        .set_agent_external_session(
            source,
            &main,
            Some(&ExternalSessionRef {
                transport: "claude-sub".into(),
                external_id: "ext-99".into(),
                pending_fork: None,
            }),
        )
        .await
        .unwrap();
    let mut sub_info = agent_info(sub.clone(), AgentKind::Sub);
    sub_info.parent = Some(main.clone());
    store
        .upsert_agent(source, &sub_info, Some("helper"))
        .await
        .unwrap();

    let res = store
        .append_user_message(
            source,
            &main,
            0,
            "m0",
            1,
            &Message::user("zephyr prompt zero"),
        )
        .await
        .unwrap();
    assert_eq!(res, MessageAdmissionResult::Appended);
    store
        .append_message(source, &main, 1, &tool_use_msg(&[("call_1", "bash")]))
        .await
        .unwrap();
    store
        .append_message(
            source,
            &main,
            2,
            &Message::tool_result(CallId::new("call_1"), "obsidian result two", false),
        )
        .await
        .unwrap();
    store
        .append_message(
            source,
            &main,
            3,
            &Message::assistant_text("quartz reply three"),
        )
        .await
        .unwrap();
    store
        .append_message(source, &main, 4, &tool_use_msg(&[("call_2", "bash")]))
        .await
        .unwrap();
    store
        .append_message(
            source,
            &main,
            5,
            &Message::tool_result(CallId::new("call_2"), "marble result five", false),
        )
        .await
        .unwrap();
    store
        .append_message(source, &sub, 0, &Message::user("subagent secret text"))
        .await
        .unwrap();

    store
        .save_compaction(source, &main, "compaction up to three", 3)
        .await
        .unwrap();
    store
        .save_compaction(source, &sub, "sub compaction", 0)
        .await
        .unwrap();
    store.save_plan(source, &sample_plan()).await.unwrap();

    store
        .add_usage(
            source,
            &main,
            1,
            &Usage {
                input_tokens: 100,
                output_tokens: 50,
                ..Usage::default()
            },
            Some(0.1),
        )
        .await
        .unwrap();
    store
        .upsert_task(&sample_task("tsk_1", source))
        .await
        .unwrap();
    store
        .admit_task(
            source,
            "task-key-1",
            "fp-task",
            &TaskId::new("tsk_1"),
            &main,
        )
        .await
        .unwrap();
    store
        .admit_attach(
            &ClientId::new("cli_1"),
            "attach-key-1",
            "fp-attach",
            source,
            true,
        )
        .await
        .unwrap();
    store
        .record_decision(source, &main, serde_json::json!({"decision": "ok"}))
        .await
        .unwrap();

    let cron_job = CronJob {
        id: CronJobId::new("cron_1"),
        name: "nightly".into(),
        schedule: CronSchedule::Every { secs: 60 },
        prompt: "check".into(),
        enabled: true,
        created_at_ms: 10,
        last_run_ms: None,
        next_run_ms: None,
        last_status: None,
    };
    let source_for_db = source.clone();
    store
        .call(move |conn| {
            crate::queries::upsert_cron_job(conn, &source_for_db, &cron_job)?;
            save_tool_inspection(
                conn,
                &sample_inspection(&source_for_db, &AgentId::main(), "call_1", Some("tsk_1")),
            )?;
            save_tool_inspection(
                conn,
                &sample_inspection(&source_for_db, &AgentId::main(), "call_2", Some("tsk_1")),
            )?;
            save_tool_inspection(
                conn,
                &sample_inspection(
                    &source_for_db,
                    &AgentId::new("agt_sub"),
                    "call_1",
                    Some("tsk_1"),
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

#[test]
fn migrate_v23_to_v24_adds_lineage_columns_and_preserves_sessions() {
    assert_eq!(SCHEMA_VERSION, 25);
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch(
        r#"
        ALTER TABLE sessions DROP COLUMN parent_session_id;
        ALTER TABLE sessions DROP COLUMN branched_from_seq;
        INSERT INTO sessions (id, name, cwd, created_at, updated_at, model, effort, mode)
        VALUES ('ses_v23', 'Legacy', '/work', 10, 20, 'mock/m1', 'medium', 'build');
        PRAGMA user_version = 23;
        "#,
    )
    .unwrap();

    migrate(&mut conn).unwrap();
    migrate(&mut conn).unwrap();

    assert_eq!(schema_version(&conn).unwrap(), 25);
    let loaded = crate::queries::get_session(&conn, &SessionId::new("ses_v23"))
        .unwrap()
        .unwrap();
    assert_eq!(loaded.name.as_deref(), Some("Legacy"));
    assert_eq!(loaded.parent_session, None);
    assert_eq!(loaded.branched_from_seq, None);
}

#[test]
fn fresh_schema_creates_lineage_columns_directly() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    let cols: Vec<String> = conn
        .prepare("PRAGMA table_info(sessions);")
        .unwrap()
        .query_map([], |row| row.get(1))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(cols.iter().any(|c| c == "parent_session_id"), "{cols:?}");
    assert!(cols.iter().any(|c| c == "branched_from_seq"), "{cols:?}");
}

#[tokio::test]
async fn full_clone_copies_main_state_and_drops_ephemeral_tables() {
    let store = Store::open_in_memory().unwrap();
    let source = SessionId::new("ses_src");
    let cloned = SessionId::new("ses_clone");
    let main = AgentId::main();
    seed_rich_session(&store, &source).await;

    let meta = store
        .clone_session(&source, &cloned, None, false, None)
        .await
        .unwrap();

    assert_eq!(meta.id, cloned);
    assert_eq!(meta.name.as_deref(), Some("Alpha (clone)"));
    assert_eq!(meta.parent_session, Some(source.clone()));
    assert_eq!(meta.branched_from_seq, None);
    assert_eq!(meta.git_branch.as_deref(), Some("feat/clone"));
    assert_eq!(meta.first_prompt.as_deref(), Some("initial prompt text"));
    assert!(meta.zdr);
    assert!(!meta.pinned);
    assert!(meta.fusion.is_some());
    assert_eq!(meta.attached, vec!["/srv/secret.txt"]);
    assert!(meta.created_at_ms > 100);
    assert_eq!(meta.created_at_ms, meta.updated_at_ms);

    let agents = store.list_agents(&cloned).await.unwrap();
    assert_eq!(agents.len(), 1);
    let cloned_main = &agents[0];
    assert_eq!(cloned_main.id, main);
    assert_eq!(cloned_main.status, AgentStatus::Idle);
    assert_eq!(cloned_main.activity, None);
    assert_eq!(cloned_main.finished_at_ms, None);
    assert_eq!(cloned_main.tokens_in, 0);
    assert_eq!(cloned_main.tokens_out, 0);
    assert_eq!(cloned_main.summary, None);
    assert_eq!(cloned_main.error, None);

    let restore = store.agent_restore(&cloned, &main).await.unwrap();
    assert_eq!(restore.external_session, None);
    assert_eq!(restore.stopped_by, None);

    let msgs = store.load_messages(&cloned, &main).await.unwrap();
    assert_eq!(msgs.len(), 6);
    assert_eq!(
        msgs.iter().map(|m| m.seq).collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4, 5]
    );
    assert!(
        store
            .load_messages(&cloned, &AgentId::new("agt_sub"))
            .await
            .unwrap()
            .is_empty()
    );

    assert_eq!(
        store.load_compaction(&cloned, &main).await.unwrap(),
        Some(("compaction up to three".into(), 3))
    );
    assert_eq!(store.load_plan(&cloned).await.unwrap(), sample_plan());

    let cloned_for_db = cloned.clone();
    store
        .call(move |conn| {
            let archived: i64 = conn.query_row(
                "SELECT archived FROM sessions WHERE id = ?1;",
                params![cloned_for_db.as_str()],
                |row| row.get(0),
            )?;
            assert_eq!(archived, 0);

            for table in [
                "usage",
                "tasks",
                "task_admissions",
                "cron_jobs",
                "message_admissions",
                "attach_admissions",
                "measurements",
            ] {
                assert_eq!(count_rows(conn, table, &cloned_for_db), 0, "table {table}");
            }

            let insp1 = load_tool_inspection(
                conn,
                &cloned_for_db,
                &AgentId::main(),
                &CallId::new("call_1"),
            )?
            .unwrap();
            assert_eq!(insp1.output_task, None);
            assert_eq!(insp1.result.as_deref(), Some("hi"));
            let insp2 = load_tool_inspection(
                conn,
                &cloned_for_db,
                &AgentId::main(),
                &CallId::new("call_2"),
            )?
            .unwrap();
            assert_eq!(insp2.output_task, None);
            assert_eq!(
                load_tool_inspection(
                    conn,
                    &cloned_for_db,
                    &AgentId::new("agt_sub"),
                    &CallId::new("call_1"),
                )?,
                None
            );
            Ok(())
        })
        .await
        .unwrap();

    let hits = store.search("obsidian", 10).await.unwrap();
    let hit_sessions: Vec<_> = hits.iter().map(|h| h.session.clone()).collect();
    assert!(hit_sessions.contains(&source));
    assert!(hit_sessions.contains(&cloned));
}

#[tokio::test]
async fn inclusive_branch_filters_messages_compaction_plans_and_inspections() {
    let store = Store::open_in_memory().unwrap();
    let source = SessionId::new("ses_inc_src");
    let before_comp = SessionId::new("ses_inc_before");
    let after_comp = SessionId::new("ses_inc_after");
    let main = AgentId::main();
    seed_rich_session(&store, &source).await;

    let meta_before = store
        .clone_session(&source, &before_comp, Some(2), false, None)
        .await
        .unwrap();
    assert_eq!(meta_before.name.as_deref(), Some("Alpha (branch)"));
    assert_eq!(meta_before.parent_session, Some(source.clone()));
    assert_eq!(meta_before.branched_from_seq, Some(2));
    let rows_before = store.load_messages(&before_comp, &main).await.unwrap();
    assert_eq!(
        rows_before.iter().map(|r| r.seq).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(
        store.load_compaction(&before_comp, &main).await.unwrap(),
        None
    );
    assert_eq!(
        store.load_plan(&before_comp).await.unwrap(),
        Plan::default()
    );

    let before_db = before_comp.clone();
    store
        .call(move |conn| {
            assert!(
                load_tool_inspection(conn, &before_db, &AgentId::main(), &CallId::new("call_1"))?
                    .is_some()
            );
            assert!(
                load_tool_inspection(conn, &before_db, &AgentId::main(), &CallId::new("call_2"))?
                    .is_none()
            );
            Ok(())
        })
        .await
        .unwrap();

    let meta_after = store
        .clone_session(&source, &after_comp, Some(3), false, Some("Custom branch"))
        .await
        .unwrap();
    assert_eq!(meta_after.name.as_deref(), Some("Custom branch"));
    assert_eq!(meta_after.branched_from_seq, Some(3));
    assert_eq!(
        store.load_compaction(&after_comp, &main).await.unwrap(),
        Some(("compaction up to three".into(), 3))
    );
    assert_eq!(store.load_plan(&after_comp).await.unwrap(), Plan::default());
}

#[tokio::test]
async fn exclusive_branch_drops_target_message_and_handles_empty_prefix() {
    let store = Store::open_in_memory().unwrap();
    let source = SessionId::new("ses_exc_src");
    let branch = SessionId::new("ses_exc_mid");
    let empty = SessionId::new("ses_exc_zero");
    let main = AgentId::main();
    seed_rich_session(&store, &source).await;

    let meta = store
        .clone_session(&source, &branch, Some(3), true, None)
        .await
        .unwrap();
    assert_eq!(meta.branched_from_seq, Some(2));
    let rows = store.load_messages(&branch, &main).await.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.seq).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(store.load_compaction(&branch, &main).await.unwrap(), None);
    assert_eq!(store.load_plan(&branch).await.unwrap(), Plan::default());

    let empty_meta = store
        .clone_session(&source, &empty, Some(0), true, None)
        .await
        .unwrap();
    assert_eq!(empty_meta.parent_session, Some(source));
    assert_eq!(empty_meta.branched_from_seq, None);
    assert!(store.load_messages(&empty, &main).await.unwrap().is_empty());
}

#[tokio::test]
async fn clone_excludes_cancelled_message_admissions() {
    let store = Store::open_in_memory().unwrap();
    let source = SessionId::new("ses_cancel_src");
    let cloned = SessionId::new("ses_cancel_clone");
    let main = AgentId::main();
    store
        .upsert_session(&session_meta(source.as_str(), Some("Cancel")))
        .await
        .unwrap();
    store
        .append_user_message(&source, &main, 0, "m0", 1, &Message::user("keep zero"))
        .await
        .unwrap();
    for (seq, id, stop) in [
        (1, "m1", "interrupted"),
        (2, "m2", "cancelled"),
        (3, "m3", "skipped"),
    ] {
        store
            .append_user_message(&source, &main, seq, id, seq + 10, &Message::user(stop))
            .await
            .unwrap();
        store
            .mark_message_admission_terminal(&source, id, Some(stop), None)
            .await
            .unwrap();
    }
    store
        .append_user_message(&source, &main, 4, "m4", 99, &Message::user("keep four"))
        .await
        .unwrap();
    store
        .mark_message_admission_terminal(&source, "m4", Some("completed"), None)
        .await
        .unwrap();

    store
        .clone_session(&source, &cloned, None, false, None)
        .await
        .unwrap();

    let rows = store.load_messages(&cloned, &main).await.unwrap();
    assert_eq!(texts(&rows), vec!["keep zero", "keep four"]);
    assert_eq!(rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![0, 4]);
}

#[tokio::test]
async fn clone_heals_trailing_dangling_tool_uses_only() {
    let store = Store::open_in_memory().unwrap();
    let source = SessionId::new("ses_tool_src");
    let branch_on_use = SessionId::new("ses_tool_branch");
    let branch_partial = SessionId::new("ses_tool_partial");
    let after_user = SessionId::new("ses_tool_user");
    let main = AgentId::main();
    store
        .upsert_session(&session_meta(source.as_str(), Some("Tools")))
        .await
        .unwrap();
    store
        .append_message(&source, &main, 0, &Message::user("run tools"))
        .await
        .unwrap();
    store
        .append_message(
            &source,
            &main,
            1,
            &tool_use_msg(&[("c1", "bash"), ("c2", "read")]),
        )
        .await
        .unwrap();
    store
        .append_message(
            &source,
            &main,
            2,
            &Message::tool_result(CallId::new("c1"), "ok c1", false),
        )
        .await
        .unwrap();
    store
        .append_message(&source, &main, 3, &Message::user("moving on"))
        .await
        .unwrap();

    store
        .clone_session(&source, &branch_on_use, Some(1), false, None)
        .await
        .unwrap();
    let rows = store.load_messages(&branch_on_use, &main).await.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.seq).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(rows[2].message.role, Role::Tool);
    assert_eq!(rows[3].message.role, Role::Tool);
    assert_eq!(
        rows[2].message.content,
        vec![ContentBlock::ToolResult {
            call_id: CallId::new("c1"),
            content: "[cancelled: session branched before tool result]".into(),
            is_error: true,
        }]
    );
    assert_eq!(
        rows[3].message.content,
        vec![ContentBlock::ToolResult {
            call_id: CallId::new("c2"),
            content: "[cancelled: session branched before tool result]".into(),
            is_error: true,
        }]
    );

    store
        .clone_session(&source, &branch_partial, Some(2), false, None)
        .await
        .unwrap();
    let partial = store.load_messages(&branch_partial, &main).await.unwrap();
    assert_eq!(
        partial.iter().map(|r| r.seq).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(
        partial[3].message.content,
        vec![ContentBlock::ToolResult {
            call_id: CallId::new("c2"),
            content: "[cancelled: session branched before tool result]".into(),
            is_error: true,
        }]
    );

    // A stranded mid-history ToolUse behind a trailing User message must not get
    // an out-of-place ToolResult appended after the User message.
    store
        .clone_session(&source, &after_user, Some(3), false, None)
        .await
        .unwrap();
    let after = store.load_messages(&after_user, &main).await.unwrap();
    assert_eq!(
        after.iter().map(|r| r.seq).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(after[3].message.role, Role::User);
}

#[tokio::test]
async fn clone_errors_for_missing_or_self_target_and_caps_default_name() {
    let store = Store::open_in_memory().unwrap();
    let missing = SessionId::new("ses_missing");
    let target = SessionId::new("ses_target");
    let err = store
        .clone_session(&missing, &target, None, false, None)
        .await
        .unwrap_err();
    assert!(matches!(err, StoreError::NotFound(_)), "unexpected: {err}");

    let long_name = "a".repeat(NAME_MAX_CHARS);
    let src = SessionId::new("ses_long");
    store
        .upsert_session(&session_meta(src.as_str(), Some(&long_name)))
        .await
        .unwrap();
    let self_err = store
        .clone_session(&src, &src, None, false, None)
        .await
        .unwrap_err();
    assert!(
        matches!(self_err, StoreError::Invalid(_)),
        "unexpected: {self_err}"
    );

    let cloned = store
        .clone_session(&src, &target, Some(5), false, None)
        .await
        .unwrap();
    let name = cloned.name.unwrap();
    assert!(name.ends_with(" (branch)"), "{name}");
    assert_eq!(name.chars().count(), NAME_MAX_CHARS);
}

#[tokio::test]
async fn upsert_session_and_generated_title_preserve_lineage() {
    let store = Store::open_in_memory().unwrap();
    let source = SessionId::new("ses_lin_src");
    let cloned = SessionId::new("ses_lin_clone");
    store
        .upsert_session(&session_meta(source.as_str(), Some("Root")))
        .await
        .unwrap();
    let mut created = store
        .clone_session(&source, &cloned, Some(7), false, None)
        .await
        .unwrap();
    assert_eq!(created.parent_session, Some(source.clone()));
    assert_eq!(created.branched_from_seq, Some(7));

    // Caller writes back SessionMeta with cleared lineage fields (e.g. rename).
    created.name = Some("Renamed branch".into());
    created.parent_session = None;
    created.branched_from_seq = None;
    store.upsert_session(&created).await.unwrap();

    let reloaded = store.get_session(&cloned).await.unwrap().unwrap();
    assert_eq!(reloaded.name.as_deref(), Some("Renamed branch"));
    assert_eq!(reloaded.parent_session, Some(source.clone()));
    assert_eq!(reloaded.branched_from_seq, Some(7));

    // Generated title update also leaves lineage untouched.
    store
        .call({
            let cloned = cloned.clone();
            move |conn| {
                conn.execute(
                    "UPDATE sessions SET name = NULL WHERE id = ?1;",
                    params![cloned.as_str()],
                )?;
                Ok(())
            }
        })
        .await
        .unwrap();
    assert!(
        store
            .set_generated_title(&cloned, "Auto title", 999)
            .await
            .unwrap()
    );
    let after_title = store.get_session(&cloned).await.unwrap().unwrap();
    assert_eq!(after_title.name.as_deref(), Some("Auto title"));
    assert_eq!(after_title.parent_session, Some(source));
    assert_eq!(after_title.branched_from_seq, Some(7));
}

#[tokio::test]
async fn full_clone_preserves_antigravity_pending_fork_while_partial_branch_clears_it() {
    let store = Store::open_in_memory().unwrap();
    let src = SessionId::new("ses_agy_src");
    let full = SessionId::new("ses_agy_full");
    let branch = SessionId::new("ses_agy_branch");
    let main = AgentId::main();
    store
        .upsert_session(&session_meta(src.as_str(), Some("Agy")))
        .await
        .unwrap();
    store
        .upsert_agent(&src, &agent_info(main.clone(), AgentKind::Main), None)
        .await
        .unwrap();
    store
        .set_agent_external_session(
            &src,
            &main,
            Some(&ExternalSessionRef::new("antigravity", "ext-parent-123")),
        )
        .await
        .unwrap();
    store
        .append_message(&src, &main, 0, &Message::user("hi"))
        .await
        .unwrap();

    store
        .clone_session(&src, &full, None, false, None)
        .await
        .unwrap();
    let full_restore = store.agent_restore(&full, &main).await.unwrap();
    assert_eq!(
        full_restore.external_session,
        Some(ExternalSessionRef::pending_fork(
            "antigravity",
            "ext-parent-123"
        ))
    );

    store
        .clone_session(&src, &branch, Some(0), false, None)
        .await
        .unwrap();
    let branch_restore = store.agent_restore(&branch, &main).await.unwrap();
    assert_eq!(branch_restore.external_session, None);
}
