//! Isolated regressions for durable tool-call inspection. No provider calls:
//! records are built through `record_tool_call` (unit) and through the real
//! `execute_tool_calls` dispatch path (F2/F3), read back through
//! `get_tool_call_details`, against each session's own store.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, RwLock};

use pled_harness_types::{
    AgentId, AgentInfo, CallId, Config, Effort, Mode, ModelRoute, SessionId, SessionMeta,
};
use serde_json::json;

use super::*;

async fn build(store: pled_harness_store::Store) -> (tempfile::TempDir, Arc<Session>) {
    let temp = tempfile::tempdir().unwrap();
    let now = pled_harness_types::now_ms();
    let route = ModelRoute {
        provider: "mock".into(),
        model: "mock-model".into(),
    };
    let session_id = SessionId::generate();
    let meta = SessionMeta {
        created_at_ms: now,
        updated_at_ms: now,
        effort: Effort::Medium,
        mode: Mode::Build,
        ..SessionMeta::new(session_id.clone(), temp.path().to_path_buf(), route.clone())
    };
    let info = AgentInfo {
        id: AgentId::main(),
        name: "main".to_string(),
        kind: pled_harness_types::AgentKind::Main,
        status: pled_harness_types::AgentStatus::Idle,
        activity: None,
        started_at_ms: now,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: route,
        effort: Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    };
    let agent = Arc::new(crate::agent::Agent::new(
        AgentId::main(),
        info,
        crate::agent::History::default(),
        pled_harness_tools::ToolRegistry::new(),
        200,
        None,
    ));
    let mut agents = BTreeMap::new();
    agents.insert(AgentId::main(), agent);
    let session = Arc::new(Session {
        id: session_id,
        meta: RwLock::new(meta),
        agents: RwLock::new(agents),
        agent_aliases: std::sync::Mutex::new(HashMap::new()),
        plan: RwLock::new(Default::default()),
        usage: RwLock::new(Default::default()),
        permissions: crate::permissions::PermissionState::default(),
        questions: crate::questions::QuestionState::default(),
        events: crate::transcript::EventSink::new(),
        tasks: pled_harness_exec::TaskManager::new(
            temp.path().join("spool"),
            pled_harness_types::ExecConfig::default(),
        ),
        git_mark: Default::default(),
        fusion_team: Default::default(),
        plan_write: Default::default(),
        meta_write: Default::default(),
        uploads_root: None,
        store,
        submit_lock: tokio::sync::Mutex::new(()),
        closed: std::sync::atomic::AtomicBool::new(false),
        beginner_mode: std::sync::atomic::AtomicBool::new(false),
        recovery_admissions: std::sync::Mutex::new(VecDeque::new()),
        config: Arc::new(Config::default()),
        providers: Arc::new(pled_harness_provider::ProviderRegistry::empty()),
        tools: RwLock::new(pled_harness_tools::ToolRegistry::new()),
        mcp: pled_harness_mcp::McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        app_version: "test".to_string(),
        skills: pled_harness_skills::SkillOverlay::default(),
        scheduler: crate::schedule::Scheduler::new(),
        model_flags: RwLock::new(HashMap::new()),
        global_events: crate::transcript::EventSink::new(),
        idle_watch: crate::core::IdleWatch::default(),
        ledger: crate::ledger::FileLedger::new(),
        settings_lock: tokio::sync::Mutex::new(()),
        efforts_cache: Default::default(),
    });
    // The inspection table references `sessions`: the row must exist first.
    session
        .store
        .upsert_session(&session.meta())
        .await
        .expect("session row");
    (temp, session)
}

pub(crate) async fn memory() -> (tempfile::TempDir, Arc<Session>) {
    build(pled_harness_store::Store::open_in_memory().unwrap()).await
}

fn snapshot(
    path: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> pled_harness_tools::ToolFileSnapshot {
    pled_harness_tools::ToolFileSnapshot {
        path: std::path::PathBuf::from(path),
        canonical: std::path::PathBuf::from(path),
        before: before.map(str::to_string),
        after: after.map(str::to_string),
    }
}

fn image(name: &str) -> ImageRef {
    ImageRef {
        hash: "ab".repeat(32),
        mime: "image/png".to_string(),
        width: None,
        height: None,
        name: Some(name.to_string()),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn args_and_result_round_trip_with_truncation_flags() {
    let (_temp, session) = memory().await;
    let agent = AgentId::main();
    let call = CallId::generate();
    let big_args = json!({"blob": "x".repeat(ARGS_JSON_CAP_BYTES + 16)});
    record_tool_call(
        &session,
        &agent,
        &call,
        "write",
        &big_args,
        Some("fine"),
        false,
        &[],
        &[],
        None,
    )
    .await
    .expect("persist");
    let details = get_tool_call_details(&session, &agent, &call)
        .await
        .expect("record");
    assert_eq!(details.name, "write");
    assert!(details.arguments_truncated);
    assert!(details.arguments.get("_truncated").is_some());
    assert!(!details.result_truncated);
    assert!(details.truncated);
}

#[tokio::test(flavor = "multi_thread")]
async fn result_over_cap_is_capped_with_flag() {
    let (_temp, session) = memory().await;
    let agent = AgentId::main();
    let call = CallId::generate();
    let big = "y".repeat(RESULT_CAP_BYTES + 64);
    record_tool_call(
        &session,
        &agent,
        &call,
        "bash",
        &json!({}),
        Some(&big),
        false,
        &[],
        &[],
        None,
    )
    .await
    .expect("persist");
    let details = get_tool_call_details(&session, &agent, &call)
        .await
        .expect("record");
    let result = details.result.expect("result");
    assert!(details.result_truncated);
    assert!(result.len() <= RESULT_CAP_BYTES);
    assert!(details.truncated);
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_and_wrong_agent_calls_are_explicit() {
    let (_temp, session) = memory().await;
    let agent = AgentId::main();
    let missing = get_tool_call_details(&session, &agent, &CallId::generate()).await;
    assert!(missing.is_err(), "{missing:?}");
    let wrong_agent = AgentId::generate();
    let err = get_tool_call_details(&session, &wrong_agent, &CallId::generate())
        .await
        .expect_err("unknown agent must fail");
    assert!(err.contains("agent not found"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn snapshots_stable_across_later_writes_and_store_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inspect.sqlite");
    let (_temp, session) = build(pled_harness_store::Store::open(&path).expect("open")).await;
    let agent = AgentId::main();
    let call = CallId::generate();
    record_tool_call(
        &session,
        &agent,
        &call,
        "edit",
        &json!({"path": "a.txt"}),
        Some("edited"),
        false,
        &[],
        &[snapshot("/repo/a.txt", Some("one\n"), Some("two\n"))],
        None,
    )
    .await
    .expect("persist");
    let later = CallId::generate();
    record_tool_call(
        &session,
        &agent,
        &later,
        "edit",
        &json!({"path": "a.txt"}),
        Some("edited again"),
        false,
        &[],
        &[snapshot("/repo/a.txt", Some("two\n"), Some("three\n"))],
        None,
    )
    .await
    .expect("persist");
    let first = get_tool_call_details(&session, &agent, &call)
        .await
        .expect("first");
    assert_eq!(first.patches.len(), 1);
    assert_eq!(first.patches[0].before.as_deref(), Some("one\n"));
    assert_eq!(first.patches[0].after.as_deref(), Some("two\n"));
    assert!(!first.patches[0].before_hash.is_empty());
    assert!(!first.patches[0].after_hash.is_empty());
    let session_id = session.id.clone();
    drop(session);
    let reopened_store = pled_harness_store::Store::open(&path).expect("reopen");
    let row = reopened_store
        .load_tool_inspection(&session_id, &agent, &call)
        .await
        .expect("load")
        .expect("durable row after reopen");
    assert_eq!(row.name, "edit");
    let patches: Vec<ToolFilePatch> =
        serde_json::from_str(&row.patches_json).expect("patches json");
    assert_eq!(patches[0].before.as_deref(), Some("one\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn created_deleted_and_multi_file_snapshots() {
    let (_temp, session) = memory().await;
    let agent = AgentId::main();
    let call = CallId::generate();
    record_tool_call(
        &session,
        &agent,
        &call,
        "multi_edit",
        &json!({}),
        Some("done"),
        false,
        &[],
        &[
            snapshot("/repo/new.txt", None, Some("hello\n")),
            snapshot("/repo/gone.txt", Some("bye\n"), None),
            snapshot("/repo/kept.txt", Some("a"), Some("b")),
        ],
        None,
    )
    .await
    .expect("persist");
    let details = get_tool_call_details(&session, &agent, &call)
        .await
        .expect("record");
    assert_eq!(details.patches.len(), 3);
    assert_eq!(details.patches[0].before, None);
    assert_eq!(details.patches[0].after.as_deref(), Some("hello\n"));
    assert_eq!(details.patches[1].after, None);
    assert_eq!(details.patches[1].before.as_deref(), Some("bye\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn secret_sides_withhold_text_but_keep_hashes() {
    let (_temp, session) = memory().await;
    let agent = AgentId::main();
    let call = CallId::generate();
    record_tool_call(
        &session,
        &agent,
        &call,
        "write",
        &json!({"path": ".env"}),
        Some("wrote"),
        false,
        &[],
        &[snapshot("/repo/.env", Some("TOKEN=1\n"), Some("TOKEN=2\n"))],
        None,
    )
    .await
    .expect("persist");
    let details = get_tool_call_details(&session, &agent, &call)
        .await
        .expect("record");
    assert_eq!(details.patches.len(), 1);
    assert_eq!(details.patches[0].before, None);
    assert_eq!(details.patches[0].after, None);
    assert!(!details.patches[0].before_hash.is_empty());
    assert!(details.patches[0].truncated);
}

#[tokio::test(flavor = "multi_thread")]
async fn session_isolation_between_sessions() {
    let (_a, session_a) = memory().await;
    let (_b, session_b) = memory().await;
    let agent = AgentId::main();
    let call = CallId::generate();
    record_tool_call(
        &session_a,
        &agent,
        &call,
        "read",
        &json!({}),
        Some("a-result"),
        false,
        &[],
        &[],
        None,
    )
    .await
    .expect("persist");
    let other = get_tool_call_details(&session_b, &agent, &call).await;
    assert!(
        other.is_err(),
        "cross-session record must not leak: {other:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn nonvision_human_images_still_persisted_as_refs() {
    let (_temp, session) = memory().await;
    let agent = AgentId::main();
    let call = CallId::generate();
    record_tool_call(
        &session,
        &agent,
        &call,
        "read",
        &json!({"path": "pic.png"}),
        Some("saw it"),
        false,
        &[image("pic.png")],
        &[],
        None,
    )
    .await
    .expect("persist");
    let details = get_tool_call_details(&session, &agent, &call)
        .await
        .expect("record");
    assert_eq!(details.images.len(), 1);
    assert_eq!(details.images[0].mime, "image/png");
}

/// F1: a symlink pointing at a secret classifies by its canonical target, so
/// the stored record keeps hashes/sizes only. Reads the stored JSON, not a
/// helper return, so the assertion covers what `GetToolCall` serves.
#[tokio::test(flavor = "multi_thread")]
async fn symlink_to_secret_withholds_text_in_stored_record() {
    let (_temp, session) = memory().await;
    let agent = AgentId::main();
    let call = CallId::generate();
    let link = std::path::PathBuf::from("/repo/notes.txt");
    let target = std::path::PathBuf::from("/repo/.env");
    record_tool_call(
        &session,
        &agent,
        &call,
        "write",
        &json!({"path": "notes.txt"}),
        Some("wrote"),
        false,
        &[],
        &[pled_harness_tools::ToolFileSnapshot {
            path: link,
            canonical: target,
            before: Some("TOKEN=1\n".to_string()),
            after: Some("TOKEN=2\n".to_string()),
        }],
        None,
    )
    .await
    .expect("persist");
    // What the wire serves: raw stored JSON, not a reclassified view.
    let row = session
        .store
        .load_tool_inspection(&session.id, &agent, &call)
        .await
        .expect("load")
        .expect("row");
    let patches: Vec<ToolFilePatch> =
        serde_json::from_str(&row.patches_json).expect("patches json");
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].before, None, "symlink secret text leaked");
    assert_eq!(patches[0].after, None, "symlink secret text leaked");
    assert!(!patches[0].before_hash.is_empty());
    assert!(patches[0].truncated);
    let details = get_tool_call_details(&session, &agent, &call)
        .await
        .expect("record");
    assert_eq!(details.patches[0].before, None);
    assert_eq!(details.patches[0].after, None);
}

/// F2/F3: an actual tool completion through the real dispatch path persists
/// before the follow-up `GetToolCall`; a file-backed reopen still serves it
/// (graceful close/reopen regression, not manual-record-only).
#[tokio::test(flavor = "multi_thread")]
async fn actual_completion_immediately_readable_after_close_reopen() {
    use pled_harness_tools::{Tool, ToolOutput};

    struct Echo;
    #[async_trait::async_trait]
    impl Tool for Echo {
        fn name(&self) -> &str {
            "echo_f2f3"
        }
        fn description(&self) -> &str {
            "echo"
        }
        fn schema(&self) -> serde_json::Value {
            serde_json::json!({"type": "object"})
        }
        fn kind(&self) -> pled_harness_tools::ToolKind {
            pled_harness_tools::ToolKind::ReadOnly
        }
        async fn call(
            &self,
            input: serde_json::Value,
            _ctx: &pled_harness_tools::ToolCtx,
        ) -> Result<ToolOutput, pled_harness_tools::ToolError> {
            Ok(ToolOutput::text(format!("echo: {input}")))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inspect.sqlite");
    let (_temp, session) = build(pled_harness_store::Store::open(&path).expect("open")).await;
    let agent = session
        .agents
        .read()
        .unwrap()
        .get(&AgentId::main())
        .cloned()
        .expect("main");
    agent
        .tools
        .write()
        .unwrap()
        .register(std::sync::Arc::new(Echo));
    let call = CallId::generate();
    let pending = crate::turn::stream::PendingToolCall {
        call_id: call.clone(),
        name: "echo_f2f3".to_string(),
        input: serde_json::json!({"label": "f2f3"}),
        parse_err: None,
        item_seq: None,
    };
    crate::turn::tools::execute_tool_calls(
        &session,
        &agent,
        &tokio_util::sync::CancellationToken::new(),
        vec![pending],
    )
    .await;
    // Immediate fetch after completion — no retry loop.
    let details = get_tool_call_details(&session, &AgentId::main(), &call)
        .await
        .expect("immediate GetToolCall after completion");
    assert!(details.result.is_some_and(|r| r.contains("f2f3")));
    let session_id = session.id.clone();
    drop(session);
    // Graceful reopen: reopen the file store, serve from disk.
    let reopened_store = pled_harness_store::Store::open(&path).expect("reopen");
    let row = reopened_store
        .load_tool_inspection(&session_id, &AgentId::main(), &call)
        .await
        .expect("load")
        .expect("durable row after reopen");
    assert!(row.result.is_some_and(|r| r.contains("f2f3")));
}
