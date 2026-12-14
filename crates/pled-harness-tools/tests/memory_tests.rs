use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_exec::{TaskManager, TaskSpec};
use pled_harness_tools::Tool;
use pled_harness_tools::builtin::memory::MemoryTool;
use pled_harness_tools::host::{
    AgentKindDef, AgentSpec, PermissionDraft, ToolCtx, ToolHost, WaitOutcome,
};
use pled_harness_tools::output::ToolError;
use pled_harness_types::{
    AgentId, AgentInfo, CallId, ExecConfig, Mode, ModelRoute, PermissionDecision, Plan, SessionId,
    TaskId, TaskInfo, TaskProgress,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

/// The `memory` tool with the action fixed: the call shape of each of the five tools it
/// replaced (the old per-action tools took the same arguments, minus `action`).
struct Act(&'static str);

impl Act {
    async fn call(
        &self,
        mut input: serde_json::Value,
        ctx: &ToolCtx,
    ) -> Result<pled_harness_tools::ToolOutput, ToolError> {
        input["action"] = json!(self.0);
        MemoryTool::default().call(input, ctx).await
    }
}

static ENV_MUTEX: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct StubHost {
    schedule: pled_harness_tools::test_support::ScheduleStub,
    drafts: Mutex<Vec<PermissionDraft>>,
    decision: Mutex<PermissionDecision>,
    tasks: Arc<TaskManager>,
    plan: Mutex<Plan>,
    agents: Mutex<Vec<AgentInfo>>,
    /// How long a permission prompt stays open; widens the window between a
    /// tool's read of a file and its write for the concurrency tests.
    permission_delay: Duration,
}

impl StubHost {
    fn new(spool_dir: PathBuf) -> Self {
        let exec_cfg = ExecConfig::default();
        let tasks = TaskManager::new(spool_dir, exec_cfg);
        Self {
            schedule: pled_harness_tools::test_support::ScheduleStub::default(),
            drafts: Mutex::new(Vec::new()),
            decision: Mutex::new(PermissionDecision::AllowOnce),
            tasks,
            plan: Mutex::new(Plan::default()),
            agents: Mutex::new(Vec::new()),
            permission_delay: Duration::ZERO,
        }
    }

    fn slow_permissions(self, delay: Duration) -> Self {
        Self {
            permission_delay: delay,
            ..self
        }
    }
}

#[async_trait]
impl ToolHost for StubHost {
    async fn ask_question(
        &self,
        _call_id: &pled_harness_types::CallId,
        _header: String,
        _question: String,
        options: Vec<pled_harness_types::QuestionOption>,
        _multi_select: bool,
    ) -> Result<pled_harness_types::QuestionAnswer, ToolError> {
        // A stub user always takes the recommended option, or the first one.
        let index = options.iter().position(|o| o.recommended).unwrap_or(0);
        Ok(pled_harness_types::QuestionAnswer::choice(index))
    }

    async fn add_cron_job(
        &self,
        name: String,
        schedule: pled_harness_types::CronSchedule,
        prompt: String,
    ) -> Result<pled_harness_types::CronJob, ToolError> {
        self.schedule.add_cron_job(name, schedule, prompt)
    }

    fn list_cron_jobs(&self) -> Vec<pled_harness_types::CronJob> {
        self.schedule.list_cron_jobs()
    }

    async fn remove_cron_job(&self, id: &pled_harness_types::CronJobId) -> Result<(), ToolError> {
        self.schedule.remove_cron_job(id)
    }

    fn add_monitor(
        &self,
        label: String,
        condition: pled_harness_types::MonitorCondition,
        poll_interval_secs: Option<u64>,
    ) -> Result<pled_harness_types::MonitorInfo, ToolError> {
        self.schedule
            .add_monitor(label, condition, poll_interval_secs)
    }

    fn list_monitors(&self) -> Vec<pled_harness_types::MonitorInfo> {
        self.schedule.list_monitors()
    }

    fn stop_monitor(&self, id: &pled_harness_types::MonitorId) -> Result<(), ToolError> {
        self.schedule.stop_monitor(id)
    }

    async fn request_permission(
        &self,
        draft: PermissionDraft,
    ) -> pled_harness_tools::PermissionOutcome {
        let dec = *self.decision.lock().unwrap();
        self.drafts.lock().unwrap().push(draft);
        if !self.permission_delay.is_zero() {
            tokio::time::sleep(self.permission_delay).await;
        }
        pled_harness_tools::PermissionOutcome {
            decision: dec,
            reason: None,
        }
    }

    async fn spawn_task(
        &self,
        spec: TaskSpec,
    ) -> Result<pled_harness_tools::SpawnedTask, ToolError> {
        pled_harness_tools::SpawnedTask::start(&self.tasks, spec)
            .await
            .map(|(_, spawned)| spawned)
            .map_err(|e| ToolError::failed(e.to_string()))
    }

    fn task_info(&self, task: &TaskId) -> Option<TaskInfo> {
        self.tasks.info(task)
    }

    fn list_tasks(&self) -> Vec<TaskInfo> {
        self.tasks.list(None)
    }

    async fn wait_task(
        &self,
        task: &TaskId,
        timeout: Duration,
        return_on_progress: bool,
    ) -> WaitOutcome {
        let res = self.tasks.wait(task, timeout, return_on_progress).await;
        match res {
            pled_harness_exec::WaitResult::Ended(_) => WaitOutcome::Finished,
            pled_harness_exec::WaitResult::Progress(_) => WaitOutcome::Progress,
            pled_harness_exec::WaitResult::Timeout(_) => WaitOutcome::Timeout,
            pled_harness_exec::WaitResult::NotFound => WaitOutcome::Finished,
        }
    }

    async fn kill_task(&self, task: &TaskId) -> Result<(), ToolError> {
        self.tasks
            .kill(task)
            .await
            .map_err(|e| ToolError::failed(e.to_string()))
    }

    async fn task_tail(&self, task: &TaskId, lines: usize) -> Result<Vec<String>, ToolError> {
        self.tasks
            .tail(task, lines)
            .await
            .map_err(|e| ToolError::failed(e.to_string()))
    }

    async fn task_output(&self, task: &TaskId, max_chars: usize) -> Result<String, ToolError> {
        self.tasks
            .output(task, max_chars)
            .await
            .map_err(|e| ToolError::failed(e.to_string()))
    }

    fn report_task_progress(&self, task: &TaskId, progress: TaskProgress) -> Result<(), ToolError> {
        self.tasks
            .report_progress(task, progress)
            .map_err(|e| ToolError::failed(e.to_string()))
    }

    async fn spawn_agent(&self, _spec: AgentSpec) -> Result<AgentId, ToolError> {
        Ok(AgentId::generate())
    }

    fn agent_info(&self, agent: &AgentId) -> Option<AgentInfo> {
        self.agents
            .lock()
            .unwrap()
            .iter()
            .find(|a| a.id == *agent)
            .cloned()
    }

    fn list_agents(&self) -> Vec<AgentInfo> {
        self.agents.lock().unwrap().clone()
    }

    fn agent_kinds(&self) -> Vec<AgentKindDef> {
        Vec::new()
    }

    fn parse_model_route(&self, s: &str) -> Option<ModelRoute> {
        ModelRoute::parse_lossy(s)
    }

    fn request_agent_status(&self, _agent: &AgentId) -> Result<(), ToolError> {
        Ok(())
    }

    fn report_status(&self, _text: String) -> Result<(), ToolError> {
        Ok(())
    }

    async fn send_to_agent(
        &self,
        _agent: &pled_harness_types::AgentId,
        _message: String,
        _consent: Option<u64>,
    ) -> Result<pled_harness_tools::host::SendOutcome, ToolError> {
        Err(ToolError::Failed("no agents in this test".to_string()))
    }

    async fn ask_parent(
        &self,
        _call_id: &pled_harness_types::CallId,
        _question: String,
    ) -> Result<pled_harness_tools::host::ParentReply, ToolError> {
        Err(ToolError::Failed("no parent in this test".to_string()))
    }

    async fn stop_agent(&self, _agent: &AgentId) -> Result<(), ToolError> {
        Ok(())
    }

    async fn continue_agent(
        &self,
        _agent: &AgentId,
        _consent: Option<u64>,
    ) -> Result<(), ToolError> {
        Ok(())
    }

    fn plan(&self) -> Plan {
        self.plan.lock().unwrap().clone()
    }

    fn set_plan(&self, plan: Plan) {
        *self.plan.lock().unwrap() = plan;
    }

    fn emit_preview(&self, _call_id: &CallId, _preview: String) {}

    fn emit_notice(&self, _level: pled_harness_types::ToastLevel, _text: String) {}
}

fn make_ctx(cwd: PathBuf, host: Arc<dyn ToolHost>) -> ToolCtx {
    ToolCtx {
        session: SessionId::new("ses_test"),
        agent: AgentId::new("agent_test"),
        agent_name: "test_agent".to_string(),
        call_id: CallId::new("call_test"),
        cwd,
        mode: Mode::Build,
        host,
        cancel: CancellationToken::new(),
        output_cap_chars: 16_000,
        exec_yield_after: Duration::from_secs(10),
        exec_default_timeout: Duration::from_secs(30),
        tool_name: None,
        tool_kind: None,
        tools: pled_harness_tools::ToolRegistry::new(),
    }
}

/// Point the global scope at a temp dir for the duration of a test.
fn set_global(dir: &std::path::Path) {
    // SAFETY: serialised by ENV_MUTEX in every test of this file.
    unsafe {
        std::env::set_var("PLED_HOME", dir);
    }
}

fn clear_global() {
    // SAFETY: serialised by ENV_MUTEX in every test of this file.
    unsafe {
        std::env::remove_var("PLED_HOME");
    }
}

fn id_of(out: &str) -> String {
    out.split_whitespace().nth(1).unwrap().to_string()
}

#[tokio::test]
async fn test_memory_write_and_read_project_scope() {
    let _lock = ENV_MUTEX.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    set_global(&tmp.path().join("global"));
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    // Old call shape: scope + text only.
    let out = Act("write")
        .call(
            json!({"scope": "project", "text": "use rust edition 2024"}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out.content.starts_with("stored "), "{}", out.content);

    assert!(ctx.cwd.join(".pled").join("memory.db").exists());

    // Permission draft was requested for the project write.
    let drafts = host.drafts.lock().unwrap().clone();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].title, "Write .pled/memory.db");
    assert!(drafts[0].detail.contains("use rust edition 2024"));

    // Old alias reads it back.
    let read_out = Act("read")
        .call(json!({"scope": "project"}), &ctx)
        .await
        .unwrap();
    assert!(read_out.content.contains("use rust edition 2024"));
    clear_global();
}

#[tokio::test]
async fn test_memory_global_scope_no_permission_prompt_and_recall() {
    let _lock = ENV_MUTEX.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    let global_dir = tmp.path().join("home_pled");
    set_global(&global_dir);
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let out = Act("write")
        .call(
            json!({"scope": "global", "kind": "preference", "title": "Code style",
                   "text": "prefer concise code", "tags": ["style"]}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out.content.starts_with("stored "));
    assert!(global_dir.join("memory.db").exists());
    assert_eq!(
        host.drafts.lock().unwrap().len(),
        0,
        "global writes never prompt"
    );

    let found = Act("recall")
        .call(json!({"query": "concise", "scope": "global"}), &ctx)
        .await
        .unwrap();
    assert!(found.content.contains("[global/preference]"));
    assert!(found.content.contains("prefer concise code"));
    clear_global();
}

#[tokio::test]
async fn test_memory_dedupe_update_and_forget() {
    let _lock = ENV_MUTEX.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    set_global(&tmp.path().join("global"));
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let first = Act("write")
        .call(
            json!({"scope": "global", "title": "Unique", "text": "unique note"}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(first.content.starts_with("stored "));
    let second = Act("write")
        .call(
            json!({"scope": "global", "title": "unique", "text": "unique note v2"}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(second.content.starts_with("updated "));
    assert_eq!(id_of(&first.content), id_of(&second.content));

    let listed = Act("list").call(json!({}), &ctx).await.unwrap();
    assert!(listed.content.starts_with("1 memories"));

    let id = id_of(&first.content);
    let f = Act("forget").call(json!({"id": id}), &ctx).await.unwrap();
    assert!(f.content.starts_with("forgot "));
    let gone = Act("recall")
        .call(json!({"query": "unique"}), &ctx)
        .await
        .unwrap();
    assert_eq!(gone.content, "no memories found");
    assert!(Act("forget").call(json!({"id": id}), &ctx).await.is_err());
    clear_global();
}

#[tokio::test]
async fn test_memory_recall_merges_both_scopes() {
    let _lock = ENV_MUTEX.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    set_global(&tmp.path().join("global_home"));
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    Act("write")
        .call(json!({"scope": "global", "text": "global knowledge"}), &ctx)
        .await
        .unwrap();
    Act("write")
        .call(
            json!({"scope": "project", "text": "project knowledge"}),
            &ctx,
        )
        .await
        .unwrap();

    let both = Act("recall")
        .call(json!({"query": "knowledge"}), &ctx)
        .await
        .unwrap();
    assert!(both.content.contains("[global/fact]"));
    assert!(both.content.contains("[project/fact]"));
    clear_global();
}

#[tokio::test]
async fn test_memory_legacy_markdown_is_migrated() {
    let _lock = ENV_MUTEX.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    let global_dir = tmp.path().join("global_home");
    std::fs::create_dir_all(&global_dir).unwrap();
    std::fs::write(
        global_dir.join("memory.md"),
        "- legacy bullet one\n- legacy bullet two\n",
    )
    .unwrap();
    set_global(&global_dir);
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let out = Act("recall")
        .call(json!({"query": "legacy", "scope": "global"}), &ctx)
        .await
        .unwrap();
    assert!(out.content.contains("legacy bullet one"));
    assert!(out.content.contains("legacy bullet two"));
    assert!(!global_dir.join("memory.md").exists());
    assert!(global_dir.join("memory.md.migrated").exists());
    clear_global();
}

#[tokio::test]
async fn test_memory_write_permission_denied() {
    let _lock = ENV_MUTEX.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    set_global(&tmp.path().join("global"));
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    *host.decision.lock().unwrap() = PermissionDecision::Deny;
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let err = Act("write")
        .call(
            json!({"scope": "project", "text": "should be rejected"}),
            &ctx,
        )
        .await;

    assert!(matches!(err, Err(ToolError::Denied(_))));
    assert!(!ctx.cwd.join(".pled").join("memory.db").exists());
    clear_global();
}

#[tokio::test]
async fn concurrent_notes_all_survive() {
    let _lock = ENV_MUTEX.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    set_global(&tmp.path().join("global"));
    let host = Arc::new(
        StubHost::new(tmp.path().join("spool")).slow_permissions(Duration::from_millis(40)),
    );
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    // Writes that overlap (the permission prompt widens the window) must not lose
    // one another's notes.
    let notes = [
        (
            "Rust edition",
            "the workspace builds with rust edition 2024",
        ),
        ("Test runner", "integration tests run with cargo nextest"),
        ("Lint gate", "clippy warnings fail continuous integration"),
    ];
    for (title, text) in notes {
        Act("write")
            .call(
                json!({"scope": "project", "title": title, "text": text}),
                &ctx,
            )
            .await
            .unwrap();
    }
    // Three separate tools, as three concurrent `memory_write` calls would be.
    let w1 = Act("write");
    let w2 = Act("write");
    let w3 = Act("write");
    let (alpha, beta, gamma) = tokio::join!(
        w1.call(
            json!({"scope": "project", "title": "Alpha", "text": "alpha centauri is a star system"}),
            &ctx
        ),
        w2.call(
            json!({"scope": "project", "title": "Beta", "text": "beta releases ship on fridays"}),
            &ctx
        ),
        w3.call(
            json!({"scope": "project", "title": "Gamma", "text": "gamma correction applies to images"}),
            &ctx
        ),
    );
    alpha.expect("store alpha");
    beta.expect("store beta");
    gamma.expect("store gamma");

    let listed = Act("list").call(json!({}), &ctx).await.unwrap();
    assert!(
        listed.content.starts_with("6 memories"),
        "a note was lost: {}",
        listed.content
    );
    for expected in [
        "alpha centauri",
        "beta releases",
        "gamma correction",
        "nextest",
    ] {
        let found = Act("recall")
            .call(json!({"query": expected}), &ctx)
            .await
            .unwrap();
        assert!(
            found.content.contains(expected),
            "{expected} missing: {}",
            found.content
        );
    }
    clear_global();
}

/// A model continuing an old session calls `memory_write` / `memory_read` / `memory_list`
/// / `memory_forget` again: the registry rewrites each onto `memory` and the call runs.
#[tokio::test]
async fn old_memory_tool_names_dispatch_to_the_memory_tool() {
    let _lock = ENV_MUTEX.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    set_global(&tmp.path().join("global"));
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    let registry = pled_harness_tools::builtin_tools(&pled_harness_types::WebConfig::default());

    let run = async |name: &str, input: serde_json::Value| {
        let (now, input) = registry.unwrap_call(name.to_string(), input);
        assert_eq!(now, "memory", "{name}");
        registry.get(&now).unwrap().call(input, &ctx).await.unwrap()
    };
    let stored = run(
        "memory_write",
        json!({"scope": "global", "title": "Old", "text": "legacy call shape"}),
    )
    .await;
    assert!(stored.content.starts_with("stored "), "{}", stored.content);
    for name in ["memory_read", "memory_recall"] {
        let found = run(name, json!({"query": "legacy"})).await;
        assert!(found.content.contains("legacy call shape"), "{name}");
    }
    let listed = run("memory_list", json!({})).await;
    assert!(listed.content.starts_with("1 memories"));
    let forgot = run("memory_forget", json!({"id": id_of(&stored.content)})).await;
    assert!(forgot.content.starts_with("forgot "));
    clear_global();
}

#[test]
fn memory_calls_weigh_what_their_action_does() {
    use pled_harness_tools::ToolKind;
    let tool = MemoryTool::default();
    for (action, kind) in [
        ("write", ToolKind::Edit),
        ("forget", ToolKind::Edit),
        ("recall", ToolKind::ReadOnly),
        ("list", ToolKind::ReadOnly),
    ] {
        let input = json!({"action": action});
        assert_eq!(tool.kind_of(&input), kind, "{action}");
        assert_eq!(
            tool.runs_concurrently(&input, std::path::Path::new(".")),
            kind == ToolKind::ReadOnly,
            "{action}"
        );
    }
    // No (or an unknown) action is judged by the widest one.
    assert_eq!(tool.kind_of(&json!({})), ToolKind::Edit);
}

#[tokio::test]
async fn a_missing_or_unknown_action_is_refused_with_the_choices() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);
    for input in [json!({"query": "x"}), json!({"action": "erase"})] {
        let err = MemoryTool::default().call(input, &ctx).await.unwrap_err();
        assert!(
            matches!(&err, ToolError::InvalidInput(m) if m.contains("write, recall, list or forget")),
            "{err}"
        );
    }
}
