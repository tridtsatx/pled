use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_exec::{TaskManager, TaskSpec};
use pled_harness_tools::Tool;
use pled_harness_tools::builtin::agent::AgentTool;
use pled_harness_tools::builtin::bash::BashTool;
#[cfg(unix)]
use pled_harness_tools::builtin::bg::BgTool;
use pled_harness_tools::builtin::edit::EditTool;
use pled_harness_tools::builtin::glob::GlobTool;
use pled_harness_tools::builtin::grep::GrepTool;
use pled_harness_tools::builtin::ls::LsTool;
use pled_harness_tools::builtin::multi_edit::MultiEditTool;
use pled_harness_tools::builtin::plan::PlanTool;
use pled_harness_tools::builtin::read::ReadTool;
use pled_harness_tools::builtin::write::WriteTool;
use pled_harness_tools::host::{
    AgentKindDef, AgentSpec, PermissionDraft, ToolCtx, ToolHost, WaitOutcome,
};
use pled_harness_tools::output::ToolError;
use pled_harness_types::{
    AgentId, AgentInfo, AgentStatus, CallId, DiffStat, Effort, ExecConfig, Mode, ModelRoute,
    PermissionDecision, Plan, RiskLevel, SessionId, TaskId, TaskInfo, TaskProgress,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

struct StubHost {
    schedule: pled_harness_tools::test_support::ScheduleStub,
    drafts: Mutex<Vec<PermissionDraft>>,
    decision: Mutex<PermissionDecision>,
    tasks: Arc<TaskManager>,
    plan: Mutex<Plan>,
    agents: Mutex<Vec<AgentInfo>>,
    agent_kinds: Mutex<Vec<AgentKindDef>>,
    spawned_specs: Mutex<Vec<AgentSpec>>,
    models: Mutex<Vec<pled_harness_types::ModelInfo>>,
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
            agent_kinds: Mutex::new(Vec::new()),
            spawned_specs: Mutex::new(Vec::new()),
            models: Mutex::new(Vec::new()),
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
        self.drafts.lock().unwrap().push(draft.clone());
        if !self.permission_delay.is_zero() {
            tokio::time::sleep(self.permission_delay).await;
        }
        if draft.risk == Some(RiskLevel::Catastrophic) {
            return pled_harness_tools::PermissionOutcome {
                decision: PermissionDecision::Deny,
                reason: Some("catastrophic operations are denied by policy.".to_string()),
            };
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

    async fn spawn_agent(&self, spec: AgentSpec) -> Result<AgentId, ToolError> {
        let id = AgentId::generate();
        let name = spec.name.clone().unwrap_or_else(|| id.to_string());
        let info = AgentInfo {
            id: id.clone(),
            name,
            kind: pled_harness_types::AgentKind::Sub,
            status: AgentStatus::Thinking,
            activity: None,
            started_at_ms: pled_harness_types::now_ms(),
            finished_at_ms: None,
            tokens_in: 0,
            tokens_out: 42,
            model: spec
                .model
                .clone()
                .unwrap_or_else(|| ModelRoute::parse_lossy("mock/test").unwrap()),
            effort: spec.effort.unwrap_or(Effort::Medium),
            parent: None,
            summary: None,
            error: None,
        };
        self.agents.lock().unwrap().push(info);
        self.spawned_specs.lock().unwrap().push(spec);
        Ok(id)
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
        self.agent_kinds.lock().unwrap().clone()
    }

    fn parse_model_route(&self, s: &str) -> Option<ModelRoute> {
        ModelRoute::parse_lossy(s)
    }

    async fn list_models(&self) -> Vec<pled_harness_types::ModelInfo> {
        self.models.lock().unwrap().clone()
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

    async fn stop_agent(&self, agent: &AgentId) -> Result<(), ToolError> {
        if let Some(a) = self
            .agents
            .lock()
            .unwrap()
            .iter_mut()
            .find(|a| a.id == *agent)
        {
            a.status = AgentStatus::Stopped;
        }
        Ok(())
    }

    async fn continue_agent(
        &self,
        agent: &AgentId,
        _consent: Option<u64>,
    ) -> Result<(), ToolError> {
        if let Some(a) = self
            .agents
            .lock()
            .unwrap()
            .iter_mut()
            .find(|a| a.id == *agent)
        {
            a.status = AgentStatus::Thinking;
        }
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

#[tokio::test]
async fn test_read_offset_limit_and_binary() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let text_file = tmp.path().join("test.txt");
    let mut text = String::new();
    for i in 1..=10 {
        text.push_str(&format!("line {i}\n"));
    }
    tokio::fs::write(&text_file, text.as_bytes()).await.unwrap();

    let tool = ReadTool;
    let out = tool
        .call(
            json!({"path": "test.txt", "offset": 3, "limit": 4, "anchors": false}),
            &ctx,
        )
        .await
        .unwrap();

    assert!(out.content.contains("3\tline 3"));
    assert!(out.content.contains("6\tline 6"));
    assert!(!out.content.contains("line 2"));
    assert!(!out.content.contains("line 7"));
    // The cell body is the numbered output itself, expandable via ctrl+o.
    assert!(out.preview.contains("3\tline 3"));
    assert!(out.preview.contains("6\tline 6"));

    let bin_file = tmp.path().join("test.bin");
    tokio::fs::write(&bin_file, b"abc\0def").await.unwrap();
    let err = tool.call(json!({"path": "test.bin"}), &ctx).await;
    assert!(err.is_err());
}

#[tokio::test]
async fn test_write_creates_dirs_and_asks_permission() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let tool = WriteTool;
    let out = tool
        .call(
            json!({"path": "sub/dir/new.txt", "content": "hello\nworld\n"}),
            &ctx,
        )
        .await
        .unwrap();

    assert!(tmp.path().join("sub/dir/new.txt").exists());
    assert_eq!(
        out.diff,
        Some(DiffStat {
            added: 2,
            removed: 0
        })
    );

    let drafts = host.drafts.lock().unwrap().clone();
    assert_eq!(drafts.len(), 1);
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(drafts[0].title, format!("Write sub{sep}dir{sep}new.txt"));
    assert!(drafts[0].detail.contains("new file, 2 lines"));

    // Overwrite
    let out2 = tool
        .call(
            json!({"path": "sub/dir/new.txt", "content": "hello\nzed\n"}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(
        out2.diff,
        Some(DiffStat {
            added: 1,
            removed: 1
        })
    );
    let drafts = host.drafts.lock().unwrap().clone();
    assert_eq!(drafts.len(), 2);
    assert!(drafts[1].detail.contains("-world"));
    assert!(drafts[1].detail.contains("+zed"));
}

#[tokio::test]
async fn test_edit_unique_ambiguous_replace_all_atomic() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let file_path = tmp.path().join("file.txt");
    tokio::fs::write(&file_path, "hello world\nhello zed\n")
        .await
        .unwrap();

    let tool = EditTool;

    // Not found
    let err_nf = tool
        .call(
            json!({"path": "file.txt", "old_string": "missing", "new_string": "x"}),
            &ctx,
        )
        .await;
    assert!(matches!(err_nf, Err(ToolError::InvalidInput(_))));

    // Ambiguous
    let err_amb = tool
        .call(
            json!({"path": "file.txt", "old_string": "hello", "new_string": "x"}),
            &ctx,
        )
        .await;
    assert!(matches!(err_amb, Err(ToolError::InvalidInput(_))));

    // Unique match
    let out = tool
        .call(
            json!({"path": "file.txt", "old_string": "hello world", "new_string": "hi world"}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(out.content, "Edited file.txt: 1 replacement(s)");
    let content = tokio::fs::read_to_string(&file_path).await.unwrap();
    assert_eq!(content, "hi world\nhello zed\n");
    let leftovers: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| name.contains("pled-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");

    // Replace all
    let out_all = tool
        .call(
            json!({"path": "file.txt", "old_string": "world", "new_string": "earth", "replace_all": true}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(out_all.content, "Edited file.txt: 1 replacement(s)");
}

#[tokio::test]
async fn test_multi_edit_all_or_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let file_path = tmp.path().join("multi.txt");
    tokio::fs::write(&file_path, "aaa\nbbb\nccc\n")
        .await
        .unwrap();

    let tool = MultiEditTool;

    // One edit fails -> nothing written
    let err = tool
        .call(
            json!({
                "path": "multi.txt",
                "edits": [
                    {"old_string": "aaa", "new_string": "AAA"},
                    {"old_string": "missing", "new_string": "ZZZ"}
                ]
            }),
            &ctx,
        )
        .await;
    assert!(matches!(err, Err(ToolError::InvalidInput(_))));
    let untouched = tokio::fs::read_to_string(&file_path).await.unwrap();
    assert_eq!(untouched, "aaa\nbbb\nccc\n");

    // All succeed
    let out = tool
        .call(
            json!({
                "path": "multi.txt",
                "edits": [
                    {"old_string": "aaa", "new_string": "AAA"},
                    {"old_string": "bbb", "new_string": "BBB"}
                ]
            }),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out.content.contains("Edit #1: 1 replacement(s)"));
    assert!(out.content.contains("Edit #2: 1 replacement(s)"));
    let modified = tokio::fs::read_to_string(&file_path).await.unwrap();
    assert_eq!(modified, "AAA\nBBB\nccc\n");
}

// Runs real POSIX shell commands; the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn test_bash_foreground_exit_code_and_output() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = BashTool::default();

    let out_ok = tool
        .call(
            json!({"command": "echo 'hello foreground' && exit 0"}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out_ok.content.contains("hello foreground"));
    assert!(out_ok.content.ends_with("\n[exit code 0]"));
    assert!(!out_ok.is_error);

    let out_fail = tool
        .call(
            json!({"command": "echo 'failing foreground' && exit 42"}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out_fail.content.contains("failing foreground"));
    assert!(out_fail.content.ends_with("\n[exit code 42]"));
    assert!(out_fail.is_error);
}

/// A command killed by its own timeout is reported as such, not as `[exit code 0]`.
// Runs real POSIX shell commands; the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn test_bash_foreground_timeout_is_marked() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let out = BashTool::default()
        .call(
            json!({"command": "echo started; sleep 30", "timeout_secs": 1}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out.is_error);
    assert!(out.content.contains("started"));
    assert!(
        out.content.ends_with("\n[timed out after 1s, killed]"),
        "{}",
        out.content
    );
    assert!(!out.content.contains("[exit code"));
    let (timed_out, shown) = pled_harness_types::bash_marker::split_timed_out(&out.preview);
    assert!(
        timed_out,
        "the row preview carries the marker: {}",
        out.preview
    );
    assert!(shown.contains("started"));
}

/// A failing command's exit code reaches the row preview, where the clients read it.
// Runs real POSIX shell commands; the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn test_bash_failing_exit_code_is_in_the_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let out = BashTool::default()
        .call(json!({"command": "echo no; exit 2"}), &ctx)
        .await
        .unwrap();
    assert!(out.preview.ends_with("\n[exit code 2]"), "{}", out.preview);
}

/// A long build's output keeps its head as well as its tail: the first error is the
/// one that matters, and a tail-only cut lost it.
// Runs real POSIX shell commands; the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn test_bash_long_output_keeps_head_and_tail() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);
    let tool = BashTool::default();

    // Under the cap but over the old 400-line window: every line arrives.
    let out = tool
        .call(json!({"command": "seq 1 3000"}), &ctx)
        .await
        .unwrap();
    assert!(
        out.content.starts_with("1\n2\n3\n"),
        "{}",
        &out.content[..40]
    );
    assert!(out.content.contains("\n1500\n"));
    assert!(out.content.ends_with("\n3000\n[exit code 0]"));

    // Over the cap the tool still hands over both ends and its exit line: the cut to
    // `tool_output_cap_chars` is the turn loop's (`every_result_is_cut_once_at_the_
    // configured_cap`), made around the middle, so the exit line survives it.
    let out = tool
        .call(json!({"command": "seq 1 100000"}), &ctx)
        .await
        .unwrap();
    assert!(out.content.starts_with("1\n2\n3\n"));
    // The exec buffer's own bound still applies, and the real size is named.
    assert!(
        out.content
            .ends_with("\n100000\n[exit code 0, 588895 bytes total]")
    );
    assert!(out.content.chars().count() > ctx.output_cap_chars);
}

// Runs real POSIX shell commands; the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn test_bash_auto_yield() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let mut ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    ctx.exec_yield_after = Duration::from_millis(200);

    let tool = BashTool::default();
    let out = tool
        .call(json!({"command": "sleep 3"}), &ctx)
        .await
        .unwrap();
    assert!(out.task.is_some());
    assert!(out.content.contains("background"));
    assert!(out.content.contains("Command still running"));
}

// Runs real POSIX shell commands; the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn test_bash_background_immediate() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = BashTool::default();
    let start = std::time::Instant::now();
    let out = tool
        .call(json!({"command": "sleep 5", "background": true}), &ctx)
        .await
        .unwrap();
    assert!(start.elapsed() < Duration::from_millis(500));
    assert!(out.task.is_some());
    assert!(out.content.contains("status: running"));
    assert!(out.content.contains("Do not poll"));
}

// Runs real POSIX shell commands; the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn test_bash_plan_mode_denies_touch_allows_ls() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let mut ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    ctx.mode = Mode::Plan;

    let tool = BashTool::default();

    let err = tool.call(json!({"command": "touch x"}), &ctx).await;
    assert!(matches!(err, Err(ToolError::Denied(_))));
    assert_eq!(host.drafts.lock().unwrap().len(), 0);

    let ok = tool.call(json!({"command": "ls"}), &ctx).await;
    assert!(ok.is_ok());
}

#[tokio::test]
async fn test_bash_catastrophic_denial() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let mut ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    ctx.mode = Mode::Bypass;

    let tool = BashTool::default();
    let err = tool.call(json!({"command": "rm -rf ~"}), &ctx).await;
    assert!(matches!(err, Err(ToolError::Denied(_))));

    let drafts = host.drafts.lock().unwrap().clone();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].risk, Some(RiskLevel::Catastrophic));
}

#[tokio::test]
async fn test_grep_glob_ls_with_gitignore() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let host = Arc::new(StubHost::new(root.join("spool")));
    let ctx = make_ctx(root.to_path_buf(), host);

    tokio::fs::write(root.join(".gitignore"), b"ignored_dir/\n*.ignored\n")
        .await
        .unwrap();
    tokio::fs::write(root.join("file1.rs"), b"fn hello_world() {}\n")
        .await
        .unwrap();
    tokio::fs::write(root.join("file2.rs"), b"fn other() {}\n")
        .await
        .unwrap();
    tokio::fs::write(root.join("test.ignored"), b"fn hello_ignored() {}\n")
        .await
        .unwrap();
    tokio::fs::write(root.join(".hidden_file"), b"fn hello_hidden() {}\n")
        .await
        .unwrap();

    let ign_dir = root.join("ignored_dir");
    tokio::fs::create_dir_all(&ign_dir).await.unwrap();
    tokio::fs::write(ign_dir.join("sub.rs"), b"fn hello_sub() {}\n")
        .await
        .unwrap();

    // Grep
    let grep = GrepTool::default();
    let out_grep = grep.call(json!({"pattern": "hello"}), &ctx).await.unwrap();
    assert!(out_grep.content.contains("file1.rs"));
    assert!(!out_grep.content.contains("test.ignored"));
    assert!(!out_grep.content.contains("ignored_dir"));
    assert!(!out_grep.content.contains(".hidden_file"));

    // Glob
    let glob = GlobTool::default();
    let out_glob = glob.call(json!({"pattern": "*.rs"}), &ctx).await.unwrap();
    assert!(out_glob.content.contains("file1.rs"));
    assert!(out_glob.content.contains("file2.rs"));
    assert!(!out_glob.content.contains("ignored_dir"));

    // Ls
    let ls = LsTool::default();
    let out_ls = ls.call(json!({}), &ctx).await.unwrap();
    assert!(out_ls.content.contains("file1.rs"));
    assert!(out_ls.content.contains("file2.rs"));
    assert!(!out_ls.content.contains("test.ignored"));
    assert!(!out_ls.content.contains("ignored_dir"));
    assert!(!out_ls.content.contains(".hidden_file"));
}

#[tokio::test]
async fn test_plan_set_and_update() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let tool = PlanTool::default();
    let set_out = tool
        .call(
            json!({
                "action": "set",
                "items": [
                    {"content": "Step 1", "status": "done"},
                    {"content": "Step 2", "status": "active", "progress": 60},
                    {"content": "Step 3", "status": "pending"}
                ]
            }),
            &ctx,
        )
        .await
        .unwrap();

    assert!(set_out.content.contains("[x] p1: Step 1"));
    assert!(set_out.content.contains("[*] (60%) p2: Step 2"));
    assert!(set_out.content.contains("[ ] p3: Step 3"));

    let update_out = tool
        .call(
            json!({
                "action": "update",
                "item_id": "p2",
                "status": "done"
            }),
            &ctx,
        )
        .await
        .unwrap();

    assert_eq!(update_out.content, "Plan updated (p2 -> done, 2/3 done).");
    // The full plan is still there for `get`.
    let get_out = tool.call(json!({"action": "get"}), &ctx).await.unwrap();
    assert!(get_out.content.contains("[x] p2: Step 2"));
    assert!(!get_out.content.contains("(60%)"));
}

#[tokio::test]
async fn test_agent_spawn_and_list() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let tool = AgentTool;
    let spawn_out = tool
        .call(
            json!({
                "action": "spawn",
                "prompt": "Investigate bug",
                "name": "worker",
                "model": "openai/gpt-4o",
                "effort": "high"
            }),
            &ctx,
        )
        .await
        .unwrap();

    assert!(spawn_out.content.contains("Spawned agent"));
    assert!(spawn_out.content.contains("worker"));

    // An exact route on a provider without a listed catalog is taken as is.
    let spec = host.spawned_specs.lock().unwrap().last().unwrap().clone();
    assert_eq!(spec.model, Some(ModelRoute::new("openai", "gpt-4o")));
    assert_eq!(spec.effort, Some(Effort::High));

    let list_out = tool.call(json!({"action": "list"}), &ctx).await.unwrap();
    assert!(list_out.content.contains("worker"));
    assert!(list_out.content.contains("thinking"));
    assert!(list_out.content.contains("↓42"));
}

#[test]
fn test_agent_schema_offers_model_effort_and_models() {
    let schema = AgentTool.schema();
    let props = schema["properties"].as_object().unwrap();
    assert!(props.contains_key("model"));
    assert!(props.contains_key("effort"));
    assert!(props.contains_key("query"));
    let actions = schema["properties"]["action"]["enum"].as_array().unwrap();
    assert!(actions.iter().any(|a| a == "models"));
    let desc = AgentTool.description();
    assert!(desc.contains("`models` lists"), "{desc}");
}

fn catalog_model(provider: &str, id: &str, display: &str) -> pled_harness_types::ModelInfo {
    pled_harness_types::ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: display.to_string(),
        supports_reasoning: true,
        supported_efforts: Some(vec![Effort::Low, Effort::High]),
        ..pled_harness_types::ModelInfo::default()
    }
}

#[tokio::test]
async fn test_agent_spawn_resolves_a_spoken_model_name_and_effort() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    *host.models.lock().unwrap() = vec![
        catalog_model("opencode", "step-5-preview", "Step 5 Preview"),
        catalog_model("opencode", "deepseek-v4.1-flash", "DeepSeek V4.1 Flash"),
    ];
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    AgentTool
        .call(
            json!({"action": "spawn", "prompt": "hard task", "model": "step 5 preview", "effort": "high"}),
            &ctx,
        )
        .await
        .unwrap();
    let spec = host.spawned_specs.lock().unwrap().last().unwrap().clone();
    assert_eq!(
        spec.model,
        Some(ModelRoute::new("opencode", "step-5-preview"))
    );
    assert_eq!(spec.effort, Some(Effort::High));

    // Unknown names and unsupported efforts are refused, never spawned.
    for input in [
        json!({"action": "spawn", "prompt": "x", "model": "nosuchmodel"}),
        json!({"action": "spawn", "prompt": "x", "model": "deepseek v4.1 flash", "effort": "max"}),
    ] {
        let err = AgentTool.call(input.clone(), &ctx).await.unwrap_err();
        assert!(
            matches!(err, ToolError::InvalidInput(_)),
            "{input}: {err:?}"
        );
    }
    assert_eq!(host.spawned_specs.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn test_agent_models_action_lists_the_catalog() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    *host.models.lock().unwrap() = vec![
        catalog_model("opencode", "step-5-preview", "Step 5 Preview"),
        catalog_model("zai", "glm-5.3-flash", "GLM 5.3 Flash"),
    ];
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    let out = AgentTool
        .call(json!({"action": "models", "query": "glm"}), &ctx)
        .await
        .unwrap();
    assert_eq!(out.content, "zai/glm-5.3-flash · effort low/high");
}

fn reviewer_kind(tmp: &std::path::Path) -> AgentKindDef {
    AgentKindDef {
        name: "reviewer".to_string(),
        description: "Reviews code changes".to_string(),
        tools: Some(vec!["read".to_string(), "grep".to_string()]),
        model: Some("mock/review-model".to_string()),
        prompt: "You are a strict code reviewer.".to_string(),
        path: tmp.join("reviewer.md"),
    }
}

#[tokio::test]
async fn test_agent_spawn_with_named_kind() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    host.agent_kinds
        .lock()
        .unwrap()
        .push(reviewer_kind(tmp.path()));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let tool = AgentTool;
    let out = tool
        .call(
            json!({"action": "spawn", "kind": "reviewer", "prompt": "Review src/main.rs"}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out.content.contains("Spawned agent"));
    assert!(out.content.contains("reviewer"));

    let spec = host.spawned_specs.lock().unwrap().last().unwrap().clone();
    // Kind brief prepends the task prompt; kind tools/model apply; the kind name
    // is the default display name.
    assert_eq!(
        spec.prompt,
        "You are a strict code reviewer.\n\nReview src/main.rs"
    );
    assert_eq!(spec.name.as_deref(), Some("reviewer"));
    assert_eq!(
        spec.tools,
        Some(vec!["read".to_string(), "grep".to_string()])
    );
    assert_eq!(spec.model, Some(ModelRoute::new("mock", "review-model")));

    // Explicit name/tools beat the kind file; with no model in the call the
    // kind file's model stays in force.
    tool.call(
        json!({
            "action": "spawn",
            "kind": "reviewer",
            "prompt": "Review again",
            "name": "second-look",
            "tools": ["ls"]
        }),
        &ctx,
    )
    .await
    .unwrap();
    let spec = host.spawned_specs.lock().unwrap().last().unwrap().clone();
    assert_eq!(spec.name.as_deref(), Some("second-look"));
    assert_eq!(spec.model, Some(ModelRoute::new("mock", "review-model")));
    assert_eq!(spec.tools, Some(vec!["ls".to_string()]));

    // The call's model overrides the kind file's.
    tool.call(
        json!({"action": "spawn", "kind": "reviewer", "prompt": "Review once more", "model": "other/x"}),
        &ctx,
    )
    .await
    .unwrap();
    let spec = host.spawned_specs.lock().unwrap().last().unwrap().clone();
    assert_eq!(spec.model, Some(ModelRoute::new("other", "x")));
    assert_eq!(
        spec.tools,
        Some(vec!["read".to_string(), "grep".to_string()])
    );
}

/// An unknown `kind` must not cost the spawn. Pled Harness ships no built-in kinds,
/// so a model naming a plausible one is ordinary, not a mistake — and when it
/// *was* an error the model retried the same name for several turns, which read
/// as "subagents are slow to start". The contract here is: the agent exists,
/// it got the default tool set, and the model is told what was ignored and
/// what does exist so it can correct itself in one step.
#[tokio::test]
async fn test_agent_spawn_unknown_kind_warns_instead_of_refusing() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    host.agent_kinds
        .lock()
        .unwrap()
        .push(reviewer_kind(tmp.path()));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let tool = AgentTool;
    let out = tool
        .call(
            json!({"action": "spawn", "kind": "explore", "prompt": "do work"}),
            &ctx,
        )
        .await
        .expect("an unknown kind must not fail the spawn");

    let text = out.content.clone();
    assert!(
        text.contains("Spawned agent"),
        "the spawn must still happen: {text}"
    );
    assert!(
        text.contains("'explore'") && text.contains("reviewer"),
        "the note must name what was ignored and what exists: {text}"
    );
    assert!(
        !out.is_error,
        "this is a note, not a failed call the model has to recover from"
    );

    let specs = host.spawned_specs.lock().unwrap();
    assert_eq!(
        specs.len(),
        1,
        "exactly one subagent was spawned: {specs:?}"
    );
    assert_eq!(
        specs[0].tools, None,
        "with no matching kind there is no kind file to restrict tools"
    );
}

#[tokio::test]
async fn test_agent_spawn_kind_with_unresolvable_model() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let mut kind = reviewer_kind(tmp.path());
    // A route without `provider/` is unresolvable for the lossy stub.
    kind.model = Some("nosuchmodel".to_string());
    host.agent_kinds.lock().unwrap().push(kind);
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let tool = AgentTool;
    let err = tool
        .call(
            json!({"action": "spawn", "kind": "reviewer", "prompt": "do work"}),
            &ctx,
        )
        .await;
    match err {
        Err(ToolError::InvalidInput(msg)) => {
            assert!(msg.contains("unresolvable model"), "got: {msg}");
        }
        other => panic!("expected InvalidInput, got {other:?}"),
    }
}

#[tokio::test]
async fn test_agent_list_shows_kinds_without_agents() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    host.agent_kinds
        .lock()
        .unwrap()
        .push(reviewer_kind(tmp.path()));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let tool = AgentTool;
    let out = tool.call(json!({"action": "list"}), &ctx).await.unwrap();
    assert!(
        out.content.contains("Available kinds"),
        "got: {}",
        out.content
    );
    assert!(out.content.contains("reviewer"));
}

/// With no kinds defined, `list` has to say so. The old output listed agents
/// and stopped, leaving the model to guess whether `kind` was usable at all —
/// which is how it ended up inventing names and burning turns on rejected
/// spawns. The sentence has to tell it to omit the field.
#[tokio::test]
async fn test_agent_list_says_to_omit_kind_when_none_are_defined() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    assert!(
        host.agent_kinds.lock().unwrap().is_empty(),
        "this test is about the empty case"
    );

    let tool = AgentTool;
    let out = tool.call(json!({"action": "list"}), &ctx).await.unwrap();
    assert!(
        out.content.contains("omit `kind`"),
        "the empty case must tell the model what to do instead: {}",
        out.content
    );
}

#[test]
fn test_definition_ensures_common_properties() {
    let read = ReadTool;
    let def = read.definition();
    assert_eq!(def.name, "read");
    let props = &def.input_schema["properties"];
    // No call is asked for a UI label: the transcript titles a call by its tool and path.
    assert!(props.get("intent").is_none());
    // The output cap is enforced once, by the turn loop: no tool offers a way around it.
    assert!(props.get("accept_large_output").is_none());
    let req = def.input_schema["required"].as_array().unwrap();
    assert!(req.iter().all(|v| v.as_str() != Some("intent")));
}

// Runs real POSIX shell commands; the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn test_bg_lifecycle() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let bash = BashTool::default();
    let spawn_res = bash
        .call(
            json!({"command": "echo 'bg line 1' && sleep 10", "background": true}),
            &ctx,
        )
        .await
        .unwrap();
    let task_id = spawn_res.task.unwrap();
    assert!(
        spawn_res.content.contains("Do not poll") && spawn_res.content.contains("<task_finished>"),
        "{}",
        spawn_res.content
    );

    let bg = BgTool::default();
    let list_out = bg.call(json!({"action": "list"}), &ctx).await.unwrap();
    assert!(list_out.content.contains(task_id.as_str()));
    assert!(list_out.content.contains("running"));

    let prog_out = bg
        .call(
            json!({
                "action": "progress",
                "task_id": task_id.as_str(),
                "percent": 50.0
            }),
            &ctx,
        )
        .await
        .unwrap();
    assert!(prog_out.content.contains("Reported progress"));

    let status_out = bg
        .call(
            json!({
                "action": "status",
                "task_id": task_id.as_str()
            }),
            &ctx,
        )
        .await
        .unwrap();
    let id = task_id.as_str();
    let lines: Vec<&str> = status_out.content.lines().collect();
    assert_eq!(lines.len(), 2, "{}", status_out.content);
    assert!(
        lines[0].starts_with(&format!("task {id}: running (")) && lines[0].ends_with(", 50%)"),
        "{}",
        status_out.content
    );
    assert_eq!(lines[1], "cmd: echo 'bg line 1' && sleep 10");

    let kill_out = bg
        .call(
            json!({
                "action": "kill",
                "task_id": task_id.as_str()
            }),
            &ctx,
        )
        .await
        .unwrap();
    assert!(kill_out.content.contains("killed"));
}

#[tokio::test]
async fn test_outside_workspace_detection() {
    let ws_tmp = tempfile::tempdir().unwrap();
    let outside_tmp = tempfile::tempdir().unwrap();

    let host = Arc::new(StubHost::new(ws_tmp.path().join("spool")));
    let ctx = make_ctx(ws_tmp.path().to_path_buf(), host.clone());

    let outside_file = outside_tmp.path().join("outside.txt");
    let outside_path_str = outside_file.to_string_lossy().to_string();

    // Write outside workspace
    let write_tool = WriteTool;
    let write_out = write_tool
        .call(
            json!({"path": outside_path_str, "content": "hello outside\n"}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(write_out.content.contains("Wrote"));

    let drafts = host.drafts.lock().unwrap().clone();
    assert_eq!(drafts.len(), 1);
    assert!(
        drafts[0].title.contains("outside workspace"),
        "expected 'outside workspace' in title: {}",
        drafts[0].title
    );

    // Edit outside workspace
    let edit_tool = EditTool;
    let edit_out = edit_tool
        .call(
            json!({"path": outside_path_str, "old_string": "outside", "new_string": "world"}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(edit_out.content.contains("Edited"));

    let drafts = host.drafts.lock().unwrap().clone();
    assert_eq!(drafts.len(), 2);
    assert!(
        drafts[1].title.contains("outside workspace"),
        "expected 'outside workspace' in title: {}",
        drafts[1].title
    );

    // Multi-edit outside workspace
    let multi_edit_tool = MultiEditTool;
    let multi_out = multi_edit_tool
        .call(
            json!({
                "path": outside_path_str,
                "edits": [{"old_string": "world", "new_string": "earth"}]
            }),
            &ctx,
        )
        .await
        .unwrap();
    assert!(multi_out.content.contains("Multi-edited"));

    let drafts = host.drafts.lock().unwrap().clone();
    assert_eq!(drafts.len(), 3);
    assert!(
        drafts[2].title.contains("outside workspace"),
        "expected 'outside workspace' in title: {}",
        drafts[2].title
    );
}

#[tokio::test]
async fn test_webfetch_url_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = pled_harness_tools::builtin::webfetch::WebFetchTool::default();

    let err_scheme = tool
        .call(json!({"url": "ftp://example.com/file"}), &ctx)
        .await;
    assert!(matches!(err_scheme, Err(ToolError::InvalidInput(_))));

    let err_invalid = tool.call(json!({"url": "not a valid url"}), &ctx).await;
    assert!(matches!(err_invalid, Err(ToolError::InvalidInput(_))));
}

#[tokio::test]
async fn test_mcp_tools_proxy() {
    use pled_harness_mcp::McpPool;
    use pled_harness_types::McpServerConfig;
    use std::collections::BTreeMap;

    let cfg = McpServerConfig {
        command: env!("CARGO_BIN_EXE_pled-fake-mcp-tools").to_string(),
        env: BTreeMap::new(),
        lazy: false,
        timeout_secs: 5,
        ..Default::default()
    };

    let mut servers = BTreeMap::new();
    servers.insert("fake".to_string(), cfg);
    let pool = McpPool::new(servers, None, None);

    let tools = pled_harness_tools::builtin::mcp::mcp_tools(pool.clone()).await;
    assert_eq!(tools.len(), 3);

    let echo_tool = tools.iter().find(|t| t.name() == "fake__echo").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let out = echo_tool
        .call(
            json!({
                "msg": "hello from mcp",
                "intent": "testing",
                // Older models still send it; it is stripped, not forwarded.
                "accept_large_output": true
            }),
            &ctx,
        )
        .await
        .unwrap();

    assert!(out.content.contains("hello from mcp"));
    assert_eq!(out.title, "fake__echo");

    pool.shutdown().await;
}

#[tokio::test]
async fn test_mcp_resource_proxy() {
    use pled_harness_mcp::McpPool;
    use pled_harness_types::McpServerConfig;
    use std::collections::BTreeMap;

    let mut env = BTreeMap::new();
    env.insert("FAKE_MCP_RESOURCES".to_string(), "1".to_string());

    let cfg = McpServerConfig {
        command: env!("CARGO_BIN_EXE_pled-fake-mcp-tools").to_string(),
        env,
        lazy: false,
        timeout_secs: 5,
        ..Default::default()
    };

    let mut servers = BTreeMap::new();
    servers.insert("fake".to_string(), cfg);
    let pool = McpPool::new(servers, None, None);

    let tools = pled_harness_tools::builtin::mcp::mcp_tools(pool.clone()).await;
    // 3 tools (echo, fail, slow) + 1 resource proxy (fake__resource)
    assert_eq!(tools.len(), 4);

    let resource_tool = tools.iter().find(|t| t.name() == "fake__resource").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let out = resource_tool
        .call(
            json!({
                "uri": "fake://resource1",
                "intent": "reading resource",
            }),
            &ctx,
        )
        .await
        .unwrap();

    assert!(out.content.contains("content of resource1"));
    assert_eq!(out.title, "fake__resource");

    let out_blob = resource_tool
        .call(
            json!({
                "uri": "fake://resource2",
                "intent": "reading blob resource",
            }),
            &ctx,
        )
        .await
        .unwrap();

    assert!(out_blob.content.contains("[blob: image/png]"));

    pool.shutdown().await;
}

#[tokio::test]
async fn two_edits_of_one_file_both_land() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(
        StubHost::new(tmp.path().join("spool")).slow_permissions(Duration::from_millis(40)),
    );
    let ctx = make_ctx(tmp.path().to_path_buf(), host);
    let file = tmp.path().join("shared.txt");
    tokio::fs::write(&file, "aaa\nbbb\n").await.unwrap();

    // Both callers read the same starting content; without the per-path lock one
    // of the two writes would be computed from a file the other had already
    // replaced, and the first change would vanish.
    // Two separate tools, as two concurrent `edit` calls would be.
    let one = EditTool;
    let two = EditTool;
    let (first, second) = tokio::join!(
        one.call(
            json!({"path": "shared.txt", "old_string": "aaa", "new_string": "AAA"}),
            &ctx
        ),
        two.call(
            json!({"path": "./shared.txt", "old_string": "bbb", "new_string": "BBB"}),
            &ctx
        )
    );
    first.expect("first edit");
    second.expect("second edit");

    assert_eq!(
        tokio::fs::read_to_string(&file).await.unwrap(),
        "AAA\nBBB\n"
    );
    let leftovers: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| name.contains("pled-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn write_keeps_the_mode_and_caps_a_huge_permission_detail() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    let file = tmp.path().join("run.sh");
    tokio::fs::write(&file, "old\n").await.unwrap();
    tokio::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))
        .await
        .unwrap();

    WriteTool
        .call(json!({"path": "run.sh", "content": "new\n"}), &ctx)
        .await
        .unwrap();

    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(
        mode & 0o777,
        0o755,
        "an overwrite must not strip the exec bit"
    );

    let filler = "z".repeat(200_000);
    WriteTool
        .call(json!({"path": "run.sh", "content": filler}), &ctx)
        .await
        .unwrap();
    let drafts = host.drafts.lock().unwrap().clone();
    let last = drafts.last().expect("a draft");
    assert!(
        last.detail.len() <= pled_harness_tools::registry::MAX_PERMISSION_DETAIL_BYTES,
        "permission detail of {} bytes escaped the cap",
        last.detail.len()
    );
    assert!(
        last.detail.contains("output truncated"),
        "{}",
        &last.detail[..80]
    );
    assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), filler);
}

#[tokio::test]
async fn a_file_too_large_to_diff_is_refused_instead_of_loaded() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    let file = tmp.path().join("huge.txt");
    let handle = std::fs::File::create(&file).unwrap();
    handle
        .set_len(pled_harness_tools::registry::MAX_SOURCE_FILE_BYTES + 1)
        .unwrap();
    drop(handle);

    let err = EditTool
        .call(
            json!({"path": "huge.txt", "old_string": "a", "new_string": "b"}),
            &ctx,
        )
        .await
        .expect_err("too large to load whole");
    assert!(format!("{err}").contains("byte limit"), "{err}");

    let err = WriteTool
        .call(json!({"path": "huge.txt", "content": "b"}), &ctx)
        .await
        .expect_err("too large to load whole");
    assert!(format!("{err}").contains("byte limit"), "{err}");

    // Nothing was written, and nothing was asked.
    assert!(host.drafts.lock().unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// Input caps: `plan set` and `memory_write` must bound what they store and say
// so out loud. A silent cut looks exactly like a successful write, and the model
// goes on believing in content that was never stored.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_plan_set_caps_item_length_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = PlanTool::default();
    let long = "x".repeat(pled_harness_tools::builtin::plan::MAX_ITEM_CHARS + 500);
    let out = tool
        .call(json!({"action": "set", "items": [{"content": long}]}), &ctx)
        .await
        .unwrap();

    assert!(
        out.content.contains("plan input truncated"),
        "a capped set must say so: {}",
        out.content
    );

    // And what was actually stored is the bounded text, not the input.
    let plan = ctx.host.plan();
    assert_eq!(plan.items.len(), 1);
    assert_eq!(
        plan.items[0].content.chars().count(),
        pled_harness_tools::builtin::plan::MAX_ITEM_CHARS
    );
}

#[tokio::test]
async fn test_plan_set_caps_item_count_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = PlanTool::default();
    let items: Vec<serde_json::Value> = (0..30)
        .map(|i| json!({"content": format!("step {i}")}))
        .collect();
    let out = tool
        .call(json!({"action": "set", "items": items}), &ctx)
        .await
        .unwrap();

    assert!(
        out.content.contains("plan input truncated"),
        "a capped set must say so: {}",
        out.content
    );
    assert!(out.content.contains("10 item(s) past the 20-item limit"));

    let plan = ctx.host.plan();
    assert_eq!(
        plan.items.len(),
        pled_harness_tools::builtin::plan::MAX_ITEMS
    );
}

#[tokio::test]
async fn test_plan_set_within_limits_has_no_truncation_note() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = PlanTool::default();
    let out = tool
        .call(
            json!({"action": "set", "items": [{"content": "a short step"}]}),
            &ctx,
        )
        .await
        .unwrap();

    assert!(
        !out.content.contains("truncated"),
        "an uncapped set must not claim it truncated anything: {}",
        out.content
    );
}

#[tokio::test]
async fn test_plan_get_after_a_capped_set_shows_the_bounded_plan() {
    // The cap has to be below the hard output byte cap, or the model would get
    // a plan back that is itself cut with a marker it cannot act on.
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = PlanTool::default();
    let long = "y".repeat(pled_harness_tools::builtin::plan::MAX_ITEM_CHARS + 500);
    tool.call(json!({"action": "set", "items": [{"content": long}]}), &ctx)
        .await
        .unwrap();

    let got = tool.call(json!({"action": "get"}), &ctx).await.unwrap();
    assert!(
        !got.content.contains("output truncated"),
        "a plan that fits the input cap must survive `get` intact: {}",
        got.content
    );
}

// ---------------------------------------------------------------------------
// `agent`: the kind list is read at call time, because the tool description is
// served from a cache and cannot see the host.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_agent_kinds_lists_what_the_session_actually_has() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    host.agent_kinds
        .lock()
        .unwrap()
        .push(reviewer_kind(tmp.path()));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = AgentTool;
    let out = tool.call(json!({"action": "kinds"}), &ctx).await.unwrap();
    assert!(out.content.contains("reviewer"), "{}", out.content);
    assert!(out.content.contains("Reviews code changes"));
}

#[tokio::test]
async fn test_agent_kinds_names_the_empty_case() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host);

    let tool = AgentTool;
    let out = tool.call(json!({"action": "kinds"}), &ctx).await.unwrap();
    // Silence here is what had the model inventing `explore`/`reviewer`.
    assert!(
        out.content.contains("No agent kinds are defined"),
        "the empty case must be named: {}",
        out.content
    );
    assert!(out.content.contains("omit `kind`"));
}

#[tokio::test]
async fn test_agent_kinds_reflects_a_kind_added_after_the_definition_was_cached() {
    // The point of the call-time read: `Tool::description` is memoised per tool
    // and has no ToolCtx, so a kind appearing later cannot reach it. Reading at
    // call time can.
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());
    let tool = AgentTool;

    let before = tool.call(json!({"action": "kinds"}), &ctx).await.unwrap();
    assert!(before.content.contains("No agent kinds are defined"));

    // Touch the definition cache the way the turn loop does on every step.
    let _ = tool.definition();

    host.agent_kinds
        .lock()
        .unwrap()
        .push(reviewer_kind(tmp.path()));

    let after = tool.call(json!({"action": "kinds"}), &ctx).await.unwrap();
    assert!(
        after.content.contains("reviewer"),
        "a kind added after the definition was cached must still be visible: {}",
        after.content
    );
}

#[tokio::test]
async fn test_agent_kinds_is_side_effect_free() {
    // `kinds` exists so the model can look without acting; it must not spawn.
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubHost::new(tmp.path().join("spool")));
    let ctx = make_ctx(tmp.path().to_path_buf(), host.clone());

    let tool = AgentTool;
    tool.call(json!({"action": "kinds"}), &ctx).await.unwrap();
    assert!(host.spawned_specs.lock().unwrap().is_empty());
    assert!(host.list_agents().is_empty());
}
