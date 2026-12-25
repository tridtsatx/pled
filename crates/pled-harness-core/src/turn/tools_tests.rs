use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_tools::registry::MAX_TOOL_OUTPUT_BYTES;
use pled_harness_tools::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput, ToolRegistry};
use pled_harness_types::{
    AgentId, AgentInfo, CallId, Config, ContentBlock, HookRule, ModelRoute, Role, SessionMeta,
    ToolStatus, TranscriptKind,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{
    ToolCallInfo, TurnBudget, execute_tool_calls, precheck, run_single_tool,
    split_result_for_consumers, turn_budget,
};
use crate::agent::{Agent, History};
use crate::session::Session;
use crate::turn::stream::PendingToolCall;

struct TestTool {
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for TestTool {
    fn name(&self) -> &str {
        "read"
    }

    fn description(&self) -> &str {
        "test"
    }

    fn schema(&self) -> serde_json::Value {
        serde_json::json!({"type": "object"})
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    async fn call(
        &self,
        input: serde_json::Value,
        _ctx: &ToolCtx,
    ) -> Result<ToolOutput, ToolError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let label = input
            .get("label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("default");
        let slow = label == "slow"
            || input
                .get("path")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|path| path == "slow");
        if slow {
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        let content = if label == "oversized" {
            "界".repeat(MAX_TOOL_OUTPUT_BYTES)
        } else {
            format!("{label}-result")
        };
        Ok(ToolOutput::text(content))
    }
}

fn pending(label: &str) -> PendingToolCall {
    PendingToolCall {
        call_id: CallId::new(format!("call-{label}")),
        name: "read".to_string(),
        input: serde_json::json!({"label": label, "intent": label}),
        parse_err: None,
        item_seq: None,
    }
}

fn pending_batch(index: usize) -> PendingToolCall {
    let ops = (0..8)
        .map(|_| json!({"tool": "read", "input": {"path": "slow"}}))
        .collect::<Vec<_>>();
    PendingToolCall {
        call_id: CallId::new(format!("call-batch-{index}")),
        name: "batch".to_string(),
        input: json!({"ops": ops, "intent": "fanout"}),
        parse_err: None,
        item_seq: None,
    }
}

pub(super) fn test_session(
    config: Config,
    tool: Arc<dyn Tool>,
) -> (tempfile::TempDir, Arc<Session>, Arc<Agent>) {
    test_session_with_plugins(config, tool, pled_harness_plugin::PluginHost::new())
}

pub(super) fn test_session_with_plugins(
    config: Config,
    tool: Arc<dyn Tool>,
    plugins: pled_harness_plugin::PluginHost,
) -> (tempfile::TempDir, Arc<Session>, Arc<Agent>) {
    let temp = tempfile::tempdir().unwrap();
    // One id per session: the turn budgets are a process-wide ledger keyed by
    // session, and tests running side by side must not spend each other's.
    static SESSIONS: AtomicUsize = AtomicUsize::new(0);
    let session_id = pled_harness_types::SessionId::new(format!(
        "tools-test-session-{}",
        SESSIONS.fetch_add(1, Ordering::Relaxed)
    ));
    let agent_id = AgentId::main();
    let now = pled_harness_types::now_ms();
    let route = ModelRoute {
        provider: "mock".into(),
        model: "mock-model".into(),
    };
    let meta = SessionMeta {
        created_at_ms: now,
        updated_at_ms: now,
        effort: pled_harness_types::Effort::Medium,
        mode: pled_harness_types::Mode::Build,
        ..SessionMeta::new(session_id.clone(), temp.path().to_path_buf(), route.clone())
    };
    let info = AgentInfo {
        id: agent_id.clone(),
        name: "main".to_string(),
        kind: pled_harness_types::AgentKind::Main,
        status: pled_harness_types::AgentStatus::Idle,
        activity: None,
        started_at_ms: now,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: route,
        effort: pled_harness_types::Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    };
    let tools = ToolRegistry::new().with(tool);
    let agent = Arc::new(Agent::new(
        agent_id.clone(),
        info,
        History::default(),
        tools.clone(),
        200,
        None,
    ));
    let mut agents = BTreeMap::new();
    agents.insert(agent_id, agent.clone());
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
        store: pled_harness_store::Store::open_in_memory().unwrap(),
        submit_lock: tokio::sync::Mutex::new(()),
        closed: std::sync::atomic::AtomicBool::new(false),
        beginner_mode: std::sync::atomic::AtomicBool::new(false),
        recovery_admissions: std::sync::Mutex::new(VecDeque::new()),
        config: Arc::new(config),
        providers: Arc::new(pled_harness_provider::ProviderRegistry::empty()),
        tools: RwLock::new(tools),
        mcp: pled_harness_mcp::McpPool::new(Default::default(), None, None),
        plugins: Arc::new(plugins),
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
    (temp, session, agent)
}

/// What the tool produced: the result without the economy's counter line.
fn output_of(content: &str) -> String {
    content
        .rsplit_once("\n[pled #c")
        .map_or(content, |(output, _)| output)
        .to_string()
}

pub(super) fn tool_results(agent: &Agent) -> Vec<String> {
    agent
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .messages
        .iter()
        .filter(|message| message.role == Role::Tool)
        .filter_map(|message| {
            message.content.iter().find_map(|block| match block {
                ContentBlock::ToolResult { content, .. } => Some(output_of(content)),
                _ => None,
            })
        })
        .collect()
}

#[tokio::test]
async fn interrupted_lazy_call_replaces_the_provisional_dispatcher_title() {
    let (_temp, session, agent) = test_session(
        Config::default(),
        Arc::new(TestTool {
            calls: Arc::default(),
        }),
    );
    let id = CallId::generate();
    let call = ContentBlock::ToolUse {
        id: id.clone(),
        name: "tool".into(),
        input: json!({"name":"multi_edit","input":{"path":"lib.rs"},"intent":"fix imports"}),
    };
    agent
        .history
        .lock()
        .unwrap()
        .push(pled_harness_types::Message::new(
            Role::Assistant,
            vec![call],
        ));
    agent
        .transcript
        .lock()
        .unwrap()
        .upsert(pled_harness_types::TranscriptItem {
            seq: 1,
            agent: agent.id(),
            ts_ms: 0,
            kind: TranscriptKind::ToolCall {
                call_id: id.clone(),
                name: "tool".into(),
                title: "tool".into(),
                intent: None,
                status: ToolStatus::Running,
                preview: String::new(),
                diff: None,
                duration_ms: None,
                task: None,
            },
        });
    // The inspection row needs its session row (foreign key).
    session
        .store
        .upsert_session(&session.meta())
        .await
        .expect("session row");
    super::stub_dangling_tool_calls(&session, &agent).await;
    {
        let transcript = agent.transcript.lock().unwrap();
        assert!(matches!(
            &transcript.tool_item(&id).unwrap().kind,
            TranscriptKind::ToolCall { name, title, intent: Some(intent), status: ToolStatus::Error, .. }
                if name == "multi_edit" && title == "multi_edit lib.rs" && intent == "fix imports"
        ));
    }
    // The stubbed cell still opens: `GetToolCall` must not answer `unknown tool call`.
    let details = crate::tool_inspection::get_tool_call_details(&session, &agent.id(), &id)
        .await
        .expect("stubbed call has an inspection record");
    assert_eq!(details.name, "multi_edit");
    assert!(details.is_error);
    assert_eq!(details.arguments["path"], "lib.rs");
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_results_commit_in_call_order() {
    let calls = Arc::new(AtomicUsize::new(0));
    let (_temp, session, agent) = test_session(
        Config::default(),
        Arc::new(TestTool {
            calls: calls.clone(),
        }),
    );

    let interrupted = execute_tool_calls(
        &session,
        &agent,
        &CancellationToken::new(),
        vec![pending("slow"), pending("fast")],
    )
    .await;

    assert!(!interrupted);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(tool_results(&agent), ["slow-result", "fast-result"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_batches_do_not_deadlock_child_workers() {
    let calls = Arc::new(AtomicUsize::new(0));
    let (_temp, session, agent) = test_session(
        Config::default(),
        Arc::new(TestTool {
            calls: calls.clone(),
        }),
    );
    agent
        .tools
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .register(Arc::new(
            pled_harness_tools::builtin::batch::BatchTool::default(),
        ));
    let interrupted = tokio::time::timeout(
        Duration::from_secs(5),
        execute_tool_calls(
            &session,
            &agent,
            &CancellationToken::new(),
            (0..4).map(pending_batch).collect(),
        ),
    )
    .await
    .unwrap();

    assert!(!interrupted);
    assert_eq!(calls.load(Ordering::SeqCst), 32);
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_tool_output_is_capped_in_history() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut config = Config::default();
    config.context.tool_output_cap_chars = 1_000_000;
    let (_temp, session, agent) = test_session(
        config,
        Arc::new(TestTool {
            calls: calls.clone(),
        }),
    );

    execute_tool_calls(
        &session,
        &agent,
        &CancellationToken::new(),
        vec![pending("oversized")],
    )
    .await;

    let results = tool_results(&agent);
    assert_eq!(results.len(), 1);
    assert!(results[0].len() <= MAX_TOOL_OUTPUT_BYTES);
    assert!(results[0].contains("output truncated"));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_result_is_cut_once_at_the_configured_cap() {
    let calls = Arc::new(AtomicUsize::new(0));
    // The default cap (`context.tool_output_cap_chars` = 16 000): no tool and no
    // argument can lift it.
    let (_temp, session, agent) = test_session(
        Config::default(),
        Arc::new(TestTool {
            calls: calls.clone(),
        }),
    );
    let mut call = pending("oversized");
    call.input["accept_large_output"] = json!(true);

    execute_tool_calls(&session, &agent, &CancellationToken::new(), vec![call]).await;

    let results = tool_results(&agent);
    assert_eq!(results.len(), 1);
    assert!(
        results[0].chars().count() < 16_200,
        "model copy is {} chars",
        results[0].chars().count()
    );
    assert_eq!(
        results[0].matches("characters truncated").count(),
        1,
        "one cut, one marker"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_cut_off_by_the_output_limit_is_not_executed() {
    let calls = Arc::new(AtomicUsize::new(0));
    let (_temp, session, agent) = test_session(
        Config::default(),
        Arc::new(TestTool {
            calls: calls.clone(),
        }),
    );
    // What the stream hands over for a call that ended at `finish_reason: length`,
    // even when its arguments happen to parse.
    let (parse_err, input) =
        crate::turn::stream::finish_args(r#"{"label":"fn main() { Malformed"}"#, false, true);
    let call = PendingToolCall {
        call_id: CallId::new("call-cut"),
        name: "read".to_string(),
        input,
        parse_err,
        item_seq: None,
    };

    execute_tool_calls(&session, &agent, &CancellationToken::new(), vec![call]).await;

    assert_eq!(calls.load(Ordering::SeqCst), 0, "the tool must not run");
    let results = tool_results(&agent);
    assert_eq!(results.len(), 1, "the model gets an answer for the call");
    assert!(results[0].contains("cut off"), "{}", results[0]);
    assert!(results[0].contains("NOT executed"), "{}", results[0]);
    assert!(!results[0].contains("Invalid JSON"), "{}", results[0]);
}

/// A hook that leaves a marker in the session directory, then blocks.
fn blocking_hook() -> HookRule {
    HookRule {
        matcher: String::new(),
        command: if cfg!(windows) {
            "type nul > hook-started && ping -n 31 127.0.0.1 >nul"
        } else {
            "touch hook-started && exec sleep 30"
        }
        .to_string(),
        timeout_secs: 30,
    }
}

/// Wait until the hook is running: a cancel before that would not
/// interrupt the hook at all.
async fn hook_started(cwd: &std::path::Path) {
    let marker = cwd.join("hook-started");
    tokio::time::timeout(Duration::from_secs(10), async {
        while !marker.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the hook starts");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancellation_interrupts_pre_tool_hook() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut config = Config::default();
    config.hooks.pre_tool_use = vec![blocking_hook()];
    let (temp, session, agent) = test_session(
        config,
        Arc::new(TestTool {
            calls: calls.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let execution = tokio::spawn({
        let cancel = cancel.clone();
        let session = session.clone();
        let agent = agent.clone();
        async move { execute_tool_calls(&session, &agent, &cancel, vec![pending("hook")]).await }
    });

    hook_started(temp.path()).await;
    cancel.cancel();
    let interrupted = tokio::time::timeout(Duration::from_secs(2), execution)
        .await
        .unwrap()
        .unwrap();

    assert!(interrupted);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(tool_results(&agent), ["cancelled"]);
    let item = agent
        .transcript
        .lock()
        .unwrap()
        .tail
        .back()
        .cloned()
        .unwrap();
    assert!(matches!(
        &item.kind,
        TranscriptKind::ToolCall {
            status: ToolStatus::Error,
            ..
        }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancellation_interrupts_post_tool_hook() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut config = Config::default();
    config.hooks.post_tool_use = vec![blocking_hook()];
    let (temp, session, agent) = test_session(
        config,
        Arc::new(TestTool {
            calls: calls.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let execution = tokio::spawn({
        let cancel = cancel.clone();
        let session = session.clone();
        let agent = agent.clone();
        async move { execute_tool_calls(&session, &agent, &cancel, vec![pending("hook")]).await }
    });

    hook_started(temp.path()).await;
    cancel.cancel();
    let interrupted = tokio::time::timeout(Duration::from_secs(2), execution)
        .await
        .unwrap()
        .unwrap();

    assert!(interrupted);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(tool_results(&agent), ["hook-result"]);
    let item = agent
        .transcript
        .lock()
        .unwrap()
        .tail
        .back()
        .cloned()
        .unwrap();
    assert!(matches!(
        &item.kind,
        TranscriptKind::ToolCall {
            status: ToolStatus::Ok,
            ..
        }
    ));
}

struct ExecTool;

#[async_trait]
impl Tool for ExecTool {
    fn name(&self) -> &str {
        "bash"
    }
    fn description(&self) -> &str {
        "test"
    }
    fn schema(&self) -> serde_json::Value {
        serde_json::json!({"type": "object"})
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Exec
    }
    async fn call(
        &self,
        _input: serde_json::Value,
        _ctx: &ToolCtx,
    ) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text("ran"))
    }
}

static BUDGET_CALL_SEQ: AtomicUsize = AtomicUsize::new(0);

/// No call may leave before all agents have entered.
struct ProbeTool {
    active: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    entered: tokio::sync::Barrier,
}

#[async_trait]
impl Tool for ProbeTool {
    fn name(&self) -> &str {
        "read"
    }

    fn description(&self) -> &str {
        "test"
    }

    fn schema(&self) -> serde_json::Value {
        serde_json::json!({"type": "object"})
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    async fn call(
        &self,
        _input: serde_json::Value,
        _ctx: &ToolCtx,
    ) -> Result<ToolOutput, ToolError> {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        self.entered.wait().await;
        self.active.fetch_sub(1, Ordering::SeqCst);
        Ok(ToolOutput::text("probe-result"))
    }
}

/// A subagent alongside the session's main agent, sharing its tool registry.
fn subagent_of(session: &Session, main: &Agent, id: &str) -> Arc<Agent> {
    let agent_id = AgentId::new(id);
    let info = AgentInfo {
        id: agent_id.clone(),
        name: id.to_string(),
        kind: pled_harness_types::AgentKind::Sub,
        parent: Some(main.id()),
        started_at_ms: pled_harness_types::now_ms(),
        ..main.info()
    };
    let agent = Arc::new(Agent::new(
        agent_id.clone(),
        info,
        History::default(),
        main.tools
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone(),
        200,
        None,
    ));
    session
        .agents
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(agent_id, agent.clone());
    agent
}

/// Regression guard for the removed process-wide worker cap, exercised through
/// the real dispatch path rather than the semaphore directly. 24 agents is above
/// the 16 that used to be global: under that cap 16 calls would have overlapped
/// and the rest would have waited, and at 128 subagents the parent's own
/// `agent spawn` call queued behind the children it had just spawned.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_agents_do_not_queue_behind_a_process_wide_cap() {
    const AGENTS: usize = 24;

    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (_temp, session, main) = test_session(
        Config::default(),
        Arc::new(ProbeTool {
            active: active.clone(),
            peak: peak.clone(),
            entered: tokio::sync::Barrier::new(AGENTS),
        }),
    );
    let agents = (0..AGENTS)
        .map(|index| subagent_of(&session, &main, &format!("sub-{index}")))
        .collect::<Vec<_>>();

    let results = tokio::time::timeout(
        Duration::from_secs(10),
        futures::future::join_all(agents.iter().map(|agent| {
            let session = session.clone();
            let agent = agent.clone();
            async move {
                call_with_budget(
                    &session,
                    &agent,
                    turn_budget(&session, &agent),
                    "read",
                    "probe",
                )
                .await
            }
        })),
    )
    .await
    .expect("agents queued behind a process-wide worker cap");

    for out in results {
        assert_eq!(out, "probe-result");
    }
    assert_eq!(active.load(Ordering::SeqCst), 0);
    assert_eq!(
        peak.load(Ordering::SeqCst),
        AGENTS,
        "all {AGENTS} agents must have their call in flight at once"
    );
}

/// One call straight through `precheck` and `run_single_tool`, with the turn's
/// ledger handed in.
async fn call_with_budget(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    budget: Arc<TurnBudget>,
    name: &str,
    label: &str,
) -> String {
    let mut call = ToolCallInfo {
        call_id: CallId::new(format!(
            "call-{name}-{label}-{}",
            BUDGET_CALL_SEQ.fetch_add(1, Ordering::SeqCst)
        )),
        name: name.to_string(),
        input: json!({"label": label, "intent": "budget"}),
        parse_err: None,
        item_seq: 900,
        title: format!("{name} test"),
        intent: Some("budget".to_string()),
    };
    let registry = agent
        .tools
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .snapshot();
    let cancel = CancellationToken::new();
    let checks = precheck(session, agent, &cancel, &budget, &mut call).await;
    let outcome = run_single_tool(
        session.clone(),
        agent.clone(),
        cancel,
        registry,
        call,
        checks,
    )
    .await;
    match outcome.result.content.first() {
        Some(block) => match block {
            ContentBlock::ToolResult { content, .. } => output_of(content),
            other => panic!("unexpected tool result block: {other:?}"),
        },
        None => panic!("a tool call must always answer with a result"),
    }
}

/// A turn has no cap on how many calls it makes: well past the old 128 exec and
/// 1024 tool-call allowances every call still runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_has_no_per_turn_exec_or_tool_call_limit() {
    let (_temp, session, agent) = test_session(Config::default(), Arc::new(ExecTool));
    agent.set_current_turn(&pled_harness_types::TurnId::new("turn-no-call-limit"));
    let budget = turn_budget(&session, &agent);

    for index in 0..200 {
        let out = call_with_budget(
            &session,
            &agent,
            budget.clone(),
            "bash",
            &format!("free{index}"),
        )
        .await;
        assert_eq!(out, "ran", "call {index}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_turn_ledger_belongs_to_one_turn_only() {
    let (_temp, session, agent) = test_session(Config::default(), Arc::new(ExecTool));

    agent.set_current_turn(&pled_harness_types::TurnId::new("turn-1"));
    let first = turn_budget(&session, &agent);
    let again = turn_budget(&session, &agent);
    assert!(
        Arc::ptr_eq(&first, &again),
        "one turn must keep using the same ledger"
    );

    agent.set_current_turn(&pled_harness_types::TurnId::new("turn-2"));
    let next = turn_budget(&session, &agent);
    assert!(
        !Arc::ptr_eq(&first, &next),
        "a new turn must start from a clean ledger"
    );
}

// ---------------------------------------------------------------------------
// One tool result, two consumers: the model is bounded, the hooks are not.
// ---------------------------------------------------------------------------

mod consumers {
    use super::*;

    /// A result over the hard cap whose three landmarks sit in the three regions
    /// a head+tail cut distinguishes: `BEGIN` in the head, `CUTAWAY` in the part
    /// the cap drops, `TAIL` in the tail.
    ///
    /// The marker is placed on the 2/3 boundary because that is where the cut
    /// lands. Anywhere else and it proves nothing: a marker in the head or the
    /// tail survives a correct cut, and one past the end was never inside the
    /// payload. `h` and `t` fill the two regions the cut keeps, so the same
    /// string also asserts that both ends survive.
    fn oversized() -> String {
        const MARKER: &str = "CUTAWAY";
        let total = MAX_TOOL_OUTPUT_BYTES + 4_096;
        let marker_at = total * 2 / 3;
        let mut out = String::with_capacity(total);
        out.push_str("BEGIN");
        out.push_str(&"h".repeat(marker_at - out.len() - MARKER.len()));
        out.push_str(MARKER);
        out.push_str(&"t".repeat(total - out.len() - "TAIL".len()));
        out.push_str("TAIL");
        out
    }

    /// A character cap that never bites: these tests are about the byte backstop.
    const NO_CHAR_CAP: usize = 1 << 40;

    #[test]
    fn the_character_cap_cuts_the_models_copy_and_not_the_hooks() {
        let full = format!("BEGIN{}TAIL", "x".repeat(40_000));
        let (for_model, payload) =
            split_result_for_consumers(full.clone(), false, 16_000, &mut Default::default());
        assert_eq!(hook_content(&payload), full, "hooks see the whole result");
        assert_eq!(payload["truncated_for_model_at_chars"], json!(16_000));
        assert!(payload.get("truncated_for_model_at_bytes").is_none());
        assert!(
            for_model.chars().count() < 16_200,
            "bounded: {}",
            for_model.len()
        );
        assert!(for_model.contains("characters truncated"), "names the cut");
        assert!(for_model.starts_with("BEGIN") && for_model.ends_with("TAIL"));
    }

    #[test]
    fn a_result_at_the_character_cap_is_not_cut() {
        let at_cap = "y".repeat(16_000);
        let (for_model, payload) =
            split_result_for_consumers(at_cap.clone(), false, 16_000, &mut Default::default());
        assert_eq!(for_model, at_cap);
        assert!(payload.get("truncated_for_model_at_chars").is_none());
    }

    #[test]
    fn multibyte_results_are_capped_by_characters_not_bytes() {
        // 12 000 chars of 3 bytes each: 36 000 bytes, under a 16 000 char cap.
        let wide = "界".repeat(12_000);
        let (for_model, payload) =
            split_result_for_consumers(wide.clone(), false, 16_000, &mut Default::default());
        assert_eq!(for_model, wide);
        assert!(payload.get("truncated_for_model_at_chars").is_none());
    }

    fn hook_content(payload: &serde_json::Value) -> &str {
        payload["content"].as_str().expect("content is a string")
    }

    #[test]
    fn the_hook_sees_the_whole_result_and_the_model_the_slice() {
        let full = oversized();
        let (for_model, payload) =
            split_result_for_consumers(full.clone(), false, NO_CHAR_CAP, &mut Default::default());

        // The hook gets the truth: every byte, including the stretch the model
        // will never see.
        assert_eq!(hook_content(&payload), full, "the hook must not be capped");
        assert!(
            hook_content(&payload).contains("CUTAWAY"),
            "the part the model cannot see is exactly what the hook is for"
        );

        // The model gets a bounded head+tail slice, and is told it is one.
        assert!(
            for_model.len() <= MAX_TOOL_OUTPUT_BYTES,
            "model copy is {} bytes, cap is {MAX_TOOL_OUTPUT_BYTES}",
            for_model.len()
        );
        assert!(for_model.contains("output truncated"), "needs a marker");
        assert!(
            !for_model.contains("CUTAWAY"),
            "the dropped stretch must actually be gone, or the cut is not happening"
        );
        assert!(
            for_model.starts_with("BEGIN") && for_model.ends_with("TAIL"),
            "a head+tail cut keeps both ends: the model needs the end of the output \
             as much as its start, and dropping it would hide why the call finished"
        );
    }

    #[test]
    fn the_hook_is_told_where_the_models_copy_was_cut() {
        let (_, payload) =
            split_result_for_consumers(oversized(), false, NO_CHAR_CAP, &mut Default::default());
        assert_eq!(
            payload["truncated_for_model_at_bytes"],
            json!(MAX_TOOL_OUTPUT_BYTES),
            "a hook that cannot see a cut cannot tell it missed data"
        );
    }

    #[test]
    fn an_uncut_result_carries_no_truncation_note() {
        let (_, payload) = split_result_for_consumers(
            "small result".to_string(),
            true,
            NO_CHAR_CAP,
            &mut Default::default(),
        );
        assert_eq!(hook_content(&payload), "small result");
        assert_eq!(payload["is_error"], json!(true));
        assert!(
            payload.get("truncated_for_model_at_bytes").is_none(),
            "no cut happened, so claiming one would make the note a lie"
        );
    }

    #[test]
    fn the_uncut_result_reaches_the_model_unchanged() {
        let (for_model, _) = split_result_for_consumers(
            "exact".to_string(),
            false,
            NO_CHAR_CAP,
            &mut Default::default(),
        );
        assert_eq!(for_model, "exact", "an under-cap result is not a slice");
    }

    #[test]
    fn is_error_survives_the_split() {
        let (_, payload) =
            split_result_for_consumers(oversized(), true, NO_CHAR_CAP, &mut Default::default());
        assert_eq!(
            payload["is_error"],
            json!(true),
            "a failed oversized call is precisely what a post_tool_use hook greps for"
        );
    }

    #[test]
    fn parallel_step_budget_caps_eight_10k_results_within_two_caps() {
        let cap = 16_000;
        let mut outcomes: Vec<super::super::ToolOutcome> = (0..8)
            .map(|i| super::super::ToolOutcome {
                result: {
                    let mut m = pled_harness_types::Message::tool_result(
                        CallId::new(format!("call-{i}")),
                        "a".repeat(10_000),
                        false,
                    );
                    m.meta.full_reads.push(format!("file_{i}.rs"));
                    m
                },
                interrupted: false,
            })
            .collect();
        super::super::cap_group_outcomes(&mut outcomes, cap);
        let total_chars: usize = outcomes
            .iter()
            .map(|o| match &o.result.content[0] {
                ContentBlock::ToolResult { content, .. } => content.chars().count(),
                _ => 0,
            })
            .sum();
        assert!(
            total_chars <= 2 * cap,
            "combined {total_chars} exceeded 2*cap ({})",
            2 * cap
        );
        for (i, o) in outcomes.iter().enumerate() {
            assert!(
                o.result.meta.full_reads.is_empty(),
                "trimmed read must drop full_reads"
            );
            let ContentBlock::ToolResult { content, .. } = &o.result.content[0] else {
                panic!("expected tool result");
            };
            assert!(
                content.contains("ReadToolOutput") && content.contains(&format!("call-{i}")),
                "missing ReadToolOutput footer: {content}"
            );
        }
    }

    #[tokio::test]
    async fn parallel_group_trims_model_messages_but_preserves_full_inspection() {
        struct BigReadTool;

        #[async_trait]
        impl Tool for BigReadTool {
            fn name(&self) -> &str {
                "read"
            }

            fn description(&self) -> &str {
                "test"
            }

            fn schema(&self) -> serde_json::Value {
                json!({"type": "object"})
            }

            fn kind(&self) -> ToolKind {
                ToolKind::ReadOnly
            }

            async fn call(
                &self,
                input: serde_json::Value,
                _ctx: &ToolCtx,
            ) -> Result<ToolOutput, ToolError> {
                let tag = input.get("label").and_then(|v| v.as_str()).unwrap_or("x");
                Ok(ToolOutput::text(format!("{tag}:{}", "z".repeat(10_000))))
            }
        }

        let mut config = Config::default();
        config.context.tool_output_cap_chars = 16_000;
        let (_tmp, session, agent) = test_session(config, Arc::new(BigReadTool));
        session.store.upsert_session(&session.meta()).await.unwrap();
        let calls: Vec<PendingToolCall> = (0..8).map(|i| pending(&format!("p{i}"))).collect();
        let interrupted =
            execute_tool_calls(&session, &agent, &CancellationToken::new(), calls).await;
        assert!(!interrupted);

        let msgs = agent.history.lock().unwrap().messages.clone();
        assert_eq!(msgs.len(), 8);
        let total_chars: usize = msgs
            .iter()
            .map(|m| match &m.content[0] {
                ContentBlock::ToolResult { content, .. } => content.chars().count(),
                _ => 0,
            })
            .sum();
        assert!(total_chars <= 32_000, "combined={total_chars}");

        let stored = crate::tool_inspection::get_tool_call_details(
            &session,
            &agent.id(),
            &CallId::new("call-p0"),
        )
        .await
        .expect("inspection row");
        assert!(
            stored.result.as_deref().unwrap_or("").len() > 10_000,
            "ToolInspection must retain full output"
        );
    }
}
