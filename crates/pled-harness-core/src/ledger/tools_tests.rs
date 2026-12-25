//! End to end: the real `read`/`edit`/`write` tools against a `SessionHost`, two
//! agents (main + a subagent) sharing one working tree.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use pled_harness_tools::builtin::edit::EditTool;
use pled_harness_tools::builtin::read::ReadTool;
use pled_harness_tools::builtin::write::WriteTool;
use pled_harness_tools::hashline::line_hash;
use pled_harness_tools::{Tool, ToolCtx, ToolError, ToolKind};
use pled_harness_types::{AgentId, AgentInfo, CallId, Config, ModelRoute};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::agent::Agent;
use crate::compaction::CompactionPinned;
use crate::host::SessionHost;
use crate::session::Session;

fn info(id: &AgentId, name: &str, route: &ModelRoute) -> AgentInfo {
    AgentInfo {
        id: id.clone(),
        name: name.to_string(),
        kind: if id.is_main() {
            pled_harness_types::AgentKind::Main
        } else {
            pled_harness_types::AgentKind::Sub
        },
        status: pled_harness_types::AgentStatus::Idle,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: route.clone(),
        effort: pled_harness_types::Effort::Medium,
        parent: (!id.is_main()).then(AgentId::main),
        summary: None,
        error: None,
    }
}

fn sub_id() -> AgentId {
    AgentId::new("agt_reviewer")
}

/// A session in auto mode (edits need no prompt) with `main` and `reviewer`.
fn session() -> (tempfile::TempDir, Arc<Session>) {
    let temp = tempfile::tempdir().unwrap();
    let id = pled_harness_types::SessionId::generate();
    let route = ModelRoute {
        provider: "mock".into(),
        model: "mock-model".into(),
    };
    let meta = pled_harness_types::SessionMeta {
        effort: pled_harness_types::Effort::Medium,
        mode: pled_harness_types::Mode::Auto,
        ..pled_harness_types::SessionMeta::new(
            id.clone(),
            pled_harness_tools::canonicalize_best_effort(temp.path()),
            route.clone(),
        )
    };
    let tools = pled_harness_tools::ToolRegistry::new()
        .with(Arc::new(ReadTool))
        .with(Arc::new(
            pled_harness_tools::builtin::batch::BatchTool::default(),
        ));
    let mut agents = BTreeMap::new();
    for (agent_id, name) in [(AgentId::main(), "main"), (sub_id(), "reviewer")] {
        let agent = Arc::new(Agent::new(
            agent_id.clone(),
            info(&agent_id, name, &route),
            crate::agent::History::default(),
            tools.clone(),
            200,
            None,
        ));
        agents.insert(agent_id, agent);
    }
    let session = Arc::new(Session {
        id,
        meta: RwLock::new(meta),
        agents: RwLock::new(agents),
        plan: RwLock::new(pled_harness_types::Plan::default()),
        usage: RwLock::new(pled_harness_types::UsageTotals::default()),
        permissions: crate::permissions::PermissionState::default(),
        questions: crate::questions::QuestionState::default(),
        events: crate::transcript::EventSink::new(),
        tasks: pled_harness_exec::TaskManager::new(
            temp.path().join(".spool"),
            pled_harness_types::ExecConfig::default(),
        ),
        store: pled_harness_store::Store::open_in_memory().unwrap(),
        config: Arc::new(Config::default()),
        providers: Arc::new(pled_harness_provider::ProviderRegistry::empty()),
        tools: RwLock::new(tools),
        mcp: pled_harness_mcp::McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        app_version: "test".to_string(),
        skills: pled_harness_skills::SkillOverlay::default(),
        scheduler: crate::schedule::Scheduler::new(),
        ledger: crate::ledger::FileLedger::new(),
        settings_lock: tokio::sync::Mutex::new(()),
        efforts_cache: Default::default(),
        agent_aliases: std::sync::Mutex::new(Default::default()),
        git_mark: Default::default(),
        fusion_team: Default::default(),
        plan_write: Default::default(),
        meta_write: Default::default(),
        uploads_root: None,
        submit_lock: tokio::sync::Mutex::new(()),
        closed: std::sync::atomic::AtomicBool::new(false),
        beginner_mode: std::sync::atomic::AtomicBool::new(false),
        recovery_admissions: std::sync::Mutex::new(Default::default()),
        model_flags: RwLock::new(Default::default()),
        global_events: crate::transcript::EventSink::new(),
        idle_watch: crate::core::IdleWatch::default(),
    });
    (temp, session)
}

fn ctx(session: &Arc<Session>, agent: &AgentId, name: &str) -> ToolCtx {
    ToolCtx {
        session: session.id.clone(),
        agent: agent.clone(),
        agent_name: name.to_string(),
        call_id: CallId::new("call_ledger"),
        cwd: session.meta().cwd,
        mode: pled_harness_types::Mode::Auto,
        host: Arc::new(SessionHost {
            session: session.clone(),
            agent: agent.clone(),
        }),
        cancel: CancellationToken::new(),
        output_cap_chars: 16_000,
        exec_yield_after: Duration::from_secs(5),
        exec_default_timeout: Duration::from_secs(30),
        tool_name: None,
        tool_kind: None,
        tools: pled_harness_tools::ToolRegistry::default(),
    }
    .with_tool("edit", ToolKind::Edit)
}

async fn deliver(
    session: &Arc<Session>,
    name: &str,
    input: serde_json::Value,
) -> pled_harness_types::Message {
    let result = crate::turn::tools::execute_one(
        session,
        &session.main_agent().unwrap(),
        &CancellationToken::new(),
        crate::turn::stream::PendingToolCall {
            call_id: CallId::generate(),
            name: name.into(),
            input,
            parse_err: None,
            item_seq: None,
        },
    )
    .await
    .result;
    assert!(
        matches!(
            &result.content[0],
            pled_harness_types::ContentBlock::ToolResult {
                is_error: false,
                ..
            }
        ),
        "{result:?}"
    );
    result
}

async fn truncated_read_conflict(batch: bool, changed_line: usize) {
    let (dir, session) = session();
    let original: String = (1..=500).map(|i| format!("{i:080}\n")).collect();
    std::fs::write(dir.path().join("f.txt"), &original).unwrap();
    let a = ctx(&session, &AgentId::main(), "main");
    let b = ctx(&session, &sub_id(), "reviewer");
    let full = json!({"path":"f.txt","mode":"full","anchors":false});
    deliver(&session, "read", full.clone()).await;
    read(&b).await;
    replace(&b, &original, changed_line, "reviewer's change")
        .await
        .unwrap();

    let result = if batch {
        deliver(
            &session,
            "batch",
            json!({"ops":[
                {"tool":"read","input":full}, {"tool":"read","input":full}
            ]}),
        )
        .await
    } else {
        deliver(&session, "read", full).await
    };
    let pled_harness_types::ContentBlock::ToolResult { content, .. } = &result.content[0] else {
        unreachable!()
    };
    assert!(content.contains("truncated") && !content.contains("reviewer's change"));
    let write = json!({"path":"f.txt", "content":original});
    let err = WriteTool.call(write.clone(), &a).await.unwrap_err();
    assert!(
        err.to_string().contains("modified by agent reviewer"),
        "{err}"
    );
    assert!(on_disk(dir.path()).await.contains("reviewer's change"));
    deliver(
        &session,
        "read",
        json!({"path":"f.txt","offset":changed_line,"limit":1}),
    )
    .await;
    WriteTool.call(write, &a).await.unwrap();
    assert_eq!(on_disk(dir.path()).await, original);
}

#[tokio::test]
async fn read_final_cap_keeps_hidden_edit_in_conflict() {
    truncated_read_conflict(false, 250).await;
}

#[tokio::test]
async fn batch_final_share_keeps_hidden_edit_in_conflict() {
    truncated_read_conflict(true, 250).await;
    // Fits the per-op head, but not the final fair share.
    truncated_read_conflict(true, 100).await;
}

#[tokio::test]
async fn outline_takes_one_snapshot_for_all_visible_ranges() {
    let (dir, session) = session();
    let src: String = (0..30)
        .map(|i| format!("fn f{i}() {{\n{}}}\n", "    work();\n".repeat(15)))
        .collect();
    std::fs::write(dir.path().join("big.rs"), src).unwrap();
    let before = super::snapshot::SNAPSHOTS.get();
    let msg = deliver(&session, "read", json!({"path":"big.rs","mode":"outline"})).await;
    assert!(
        matches!(&msg.content[0], pled_harness_types::ContentBlock::ToolResult { content, .. } if content.matches("lines hidden").count() == 30)
    );
    assert_eq!(super::snapshot::SNAPSHOTS.get() - before, 1);
}

#[tokio::test]
async fn search_requires_delivered_full_file_at_the_same_path() {
    use crate::context_breakdown::marks::{collect, marked};
    use pled_harness_types::{ContentBlock, Message, Role};
    let (dir, session) = session();
    let src: String = (0..26)
        .map(|i| {
            format!(
                "fn f{i}() {{\n{}}}\n",
                "    important_condition();\n".repeat(8)
            )
        })
        .collect();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), &src).unwrap();
    std::fs::write(dir.path().join("lib.rs"), "different\n").unwrap();
    let search = CallId::generate();
    for (input, superseded) in [
        (json!({"path":"src/lib.rs"}), false),
        (json!({"path":"src/lib.rs","mode":"outline"}), false),
        (json!({"path":"src/lib.rs","expand":["1-3"]}), false),
        (json!({"path":"lib.rs"}), false),
        (json!({"path":"./src/lib.rs","mode":"full"}), true),
    ] {
        let read = deliver(&session, "read", input.clone()).await;
        let ContentBlock::ToolResult { call_id, .. } = &read.content[0] else {
            unreachable!()
        };
        let rows = [
            Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: search.clone(),
                    name: "grep".into(),
                    input: json!({"pattern":"important_condition"}),
                }],
            ),
            Message::tool_result(
                search.clone(),
                "src/lib.rs:10:    important_condition();",
                false,
            ),
            Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: call_id.clone(),
                    name: "read".into(),
                    input: input.clone(),
                }],
            ),
            read,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, m)| (i as u64, Arc::new(m)))
        .collect::<Vec<_>>();
        assert_eq!(
            marked(&rows, &collect(&rows)).contains_key(&search),
            superseded,
            "{input}"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_full_read_is_workspace_relative_when_the_workspace_is_a_symlink() {
    let (dir, session) = session();
    let real = dir.path().join("real");
    std::fs::create_dir_all(real.join("src")).unwrap();
    std::fs::write(real.join("src/lib.rs"), "fn main() {}\n").unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    session.meta.write().unwrap().cwd = link;
    let read = deliver(&session, "read", json!({"path":"src/lib.rs","mode":"full"})).await;
    assert_eq!(read.meta.full_reads, ["src/lib.rs"]);
}

fn numbered(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

fn anchor(content: &str, line: usize) -> String {
    let text = content.lines().nth(line - 1).unwrap_or("");
    format!("{line}#{}", line_hash(text))
}

async fn read(ctx: &ToolCtx) {
    let out = ReadTool.call(json!({"path": "f.txt"}), ctx).await.unwrap();
    out.reads.confirm(ctx);
}

async fn replace(ctx: &ToolCtx, seen: &str, line: usize, with: &str) -> Result<String, ToolError> {
    EditTool
        .call(
            json!({"path": "f.txt", "ops": [
                {"op": "replace", "start": anchor(seen, line), "lines": [with]}
            ]}),
            ctx,
        )
        .await
        .map(|out| out.content)
}

async fn on_disk(dir: &Path) -> String {
    tokio::fs::read_to_string(dir.join("f.txt")).await.unwrap()
}

#[tokio::test]
async fn a_delayed_confirmation_never_acknowledges_a_newer_write() {
    let (dir, session) = session();
    let original = numbered(5);
    std::fs::write(dir.path().join("f.txt"), &original).unwrap();
    let a = ctx(&session, &AgentId::main(), "main");
    let b = ctx(&session, &sub_id(), "reviewer");
    read(&a).await;
    read(&b).await;
    let pending = ReadTool.call(json!({"path":"f.txt"}), &a).await.unwrap();
    replace(&b, &original, 3, "newer").await.unwrap();
    pending.reads.confirm(&a);
    let err = WriteTool
        .call(json!({"path":"f.txt","content":original}), &a)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("modified by agent reviewer"),
        "{err}"
    );
    assert!(on_disk(dir.path()).await.contains("newer"));
}

#[tokio::test]
async fn edit_without_read_is_rejected_and_read_unlocks_it() {
    let (dir, session) = session();
    tokio::fs::write(dir.path().join("f.txt"), numbered(5))
        .await
        .unwrap();
    let main = ctx(&session, &AgentId::main(), "main");
    let seen = numbered(5);

    let err = replace(&main, &seen, 2, "two").await.unwrap_err();
    let ToolError::Failed(msg) = err else {
        panic!("expected a ledger rejection, got {err:?}");
    };
    assert!(msg.starts_with("read f.txt first"), "{msg}");
    assert_eq!(on_disk(dir.path()).await, seen, "nothing written");

    read(&main).await;
    replace(&main, &seen, 2, "two").await.unwrap();
    // Its own writes keep it in sync: no re-read between edits.
    let now = on_disk(dir.path()).await;
    replace(&main, &now, 3, "three").await.unwrap();
    let now = on_disk(dir.path()).await;
    replace(&main, &now, 2, "two again").await.unwrap();
}

#[tokio::test]
async fn subagent_hashline_edit_on_untouched_lines_passes_with_note() {
    let (dir, session) = session();
    tokio::fs::write(dir.path().join("f.txt"), numbered(40))
        .await
        .unwrap();
    let main = ctx(&session, &AgentId::main(), "main");
    let reviewer = ctx(&session, &sub_id(), "reviewer");
    let seen = numbered(40);
    read(&main).await;
    read(&reviewer).await;

    replace(&main, &seen, 3, "main's line").await.unwrap();
    let out = replace(&reviewer, &seen, 30, "reviewer's line")
        .await
        .unwrap();
    assert!(
        out.contains("Note: f.txt was also modified by agent main since you read it"),
        "{out}"
    );
    let now = on_disk(dir.path()).await;
    assert!(now.contains("main's line") && now.contains("reviewer's line"));
}

#[tokio::test]
async fn subagent_overwriting_main_change_is_rejected_naming_main() {
    let (dir, session) = session();
    tokio::fs::write(dir.path().join("f.txt"), numbered(10))
        .await
        .unwrap();
    let main = ctx(&session, &AgentId::main(), "main");
    let reviewer = ctx(&session, &sub_id(), "reviewer");
    let seen = numbered(10);
    read(&main).await;
    read(&reviewer).await;
    replace(&main, &seen, 5, "main's line").await.unwrap();

    // A full write from its stale copy would revert main's line.
    let err = WriteTool
        .call(json!({"path": "f.txt", "content": seen}), &reviewer)
        .await
        .unwrap_err();
    let ToolError::Failed(msg) = err else {
        panic!("expected a ledger rejection, got {err:?}");
    };
    assert!(
        msg.starts_with("f.txt was modified by agent main (1 lines changed at L5)"),
        "{msg}"
    );

    assert!(
        on_disk(dir.path()).await.contains("main's line"),
        "nothing written"
    );

    // The rejection showed line 5 with fresh anchors: one retry suffices.
    let now = on_disk(dir.path()).await;
    replace(&reviewer, &now, 5, "agreed line").await.unwrap();
    assert!(on_disk(dir.path()).await.contains("agreed line"));
}

#[tokio::test]
async fn old_string_missing_after_another_agent_edit_names_the_writer() {
    let (dir, session) = session();
    tokio::fs::write(dir.path().join("f.txt"), numbered(10))
        .await
        .unwrap();
    let main = ctx(&session, &AgentId::main(), "main");
    let reviewer = ctx(&session, &sub_id(), "reviewer");
    let seen = numbered(10);
    read(&main).await;
    read(&reviewer).await;
    replace(&main, &seen, 5, "main's line").await.unwrap();

    // The reviewer's old_string spans line 5, which main has changed.
    let err = EditTool
        .call(
            json!({"path": "f.txt", "old_string": "line 4\nline 5\nline 6\n",
                   "new_string": "block\n"}),
            &reviewer,
        )
        .await
        .unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput, got {err:?}");
    };
    assert!(msg.starts_with("f.txt was modified by agent main"), "{msg}");
    assert!(msg.contains("old_string not found"), "{msg}");
    assert!(on_disk(dir.path()).await.contains("main's line"));
}

#[tokio::test]
async fn stale_anchors_after_another_agent_edit_name_the_writer() {
    let (dir, session) = session();
    tokio::fs::write(dir.path().join("f.txt"), numbered(10))
        .await
        .unwrap();
    let main = ctx(&session, &AgentId::main(), "main");
    let reviewer = ctx(&session, &sub_id(), "reviewer");
    let seen = numbered(10);
    read(&main).await;
    read(&reviewer).await;
    replace(&main, &seen, 6, "main's line").await.unwrap();

    let err = replace(&reviewer, &seen, 6, "reviewer's line")
        .await
        .unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput, got {err:?}");
    };
    assert!(msg.starts_with("f.txt was modified by agent main"), "{msg}");
    assert!(msg.contains("stale anchor"), "hashline detail kept: {msg}");
}

#[tokio::test]
async fn new_file_by_write_needs_no_read() {
    let (dir, session) = session();
    let main = ctx(&session, &AgentId::main(), "main");
    WriteTool
        .call(json!({"path": "f.txt", "content": "a\nb\n"}), &main)
        .await
        .unwrap();
    let now = on_disk(dir.path()).await;
    replace(&main, &now, 1, "A").await.unwrap();
    assert_eq!(on_disk(dir.path()).await, "A\nb\n");
}

/// A replace across files (`WriteIntent::Replace`) runs on the current text and
/// is reviewed whole: unread files do not block it, and every write is recorded
/// — the writer is in sync afterwards, another agent's view sees the drift.
#[tokio::test]
async fn a_replace_across_unread_files_writes_and_records_them() {
    let (dir, session) = session();
    tokio::fs::write(dir.path().join("f.txt"), numbered(5))
        .await
        .unwrap();
    tokio::fs::write(dir.path().join("g.txt"), "line 2 here\n")
        .await
        .unwrap();
    let main = ctx(&session, &AgentId::main(), "main");
    let reviewer = ctx(&session, &sub_id(), "reviewer");
    let seen = numbered(5);
    read(&reviewer).await;

    let out = EditTool
        .call(
            json!({"files": "*.txt", "old_string": "line 2", "new_string": "LINE 2"}),
            &main,
        )
        .await
        .unwrap();
    assert!(
        out.content
            .starts_with("Replaced 2 match(es) in 2 file(s) matching `*.txt`:"),
        "{}",
        out.content
    );
    assert!(
        out.content.contains("Note: you had not read f.txt"),
        "{}",
        out.content
    );
    let now = on_disk(dir.path()).await;
    assert_eq!(now, seen.replace("line 2", "LINE 2"));
    assert_eq!(
        tokio::fs::read_to_string(dir.path().join("g.txt"))
            .await
            .unwrap(),
        "LINE 2 here\n"
    );

    // Recorded: main edits by anchor without a read; the reviewer sees main's change.
    replace(&main, &now, 1, "one").await.unwrap();
    let err = replace(&reviewer, &seen, 2, "reviewer's line")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("modified by agent main"), "{err}");
}

#[tokio::test]
async fn bash_hook_refresh_and_compaction_digest() {
    let (dir, session) = session();
    tokio::fs::write(dir.path().join("f.txt"), numbered(10))
        .await
        .unwrap();
    let main = ctx(&session, &AgentId::main(), "main");
    let reviewer = ctx(&session, &sub_id(), "reviewer");
    let seen = numbered(10);
    read(&main).await;
    read(&reviewer).await;

    // Main's bash command rewrites line 8; the post-tool hook refreshes the ledger.
    let changed = seen.replace("line 8\n", "line eight, rewritten by sed\n");
    tokio::fs::write(dir.path().join("f.txt"), &changed)
        .await
        .unwrap();
    let main_agent = session.main_agent().unwrap();
    crate::hooks::post_tool_use(&session, &main_agent, "bash", &json!({}), &json!({})).await;

    let digest = session.pinned_blocks_for(&sub_id()).join("\n");
    assert!(digest.contains("f.txt"), "{digest}");
    assert!(digest.contains("MODIFIED by agent main"), "{digest}");
    let mine = session.pinned_blocks_for(&AgentId::main()).join("\n");
    assert!(
        mine.contains("f.txt") && !mine.contains("MODIFIED"),
        "{mine}"
    );

    let err = replace(&reviewer, &changed, 8, "reviewer")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("modified by agent main"), "{err}");
    replace(&main, &changed, 8, "main").await.unwrap();
}
