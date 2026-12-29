//! `ToolHost`: the only interface tools use to reach the core (permissions, background
//! tasks, subagents, plan, UI previews). The core implements it; tests use a stub.

mod agent_kinds;
mod types;

pub use agent_kinds::{AgentKindDef, AgentKindWarning, discover_agent_kinds};
pub use types::{
    AgentSpec, BorrowMode, ContextHint, DeltaRead, LedgerPass, ParentReply, PermissionDraft,
    PermissionOutcome, PermissionSubject, SendOutcome, SpawnedTask, ToolCtx, ToolMediaRequest,
    UserStop, WaitOutcome, WriteIntent, WriteLock,
};

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_exec::TaskSpec;
use pled_harness_types::{
    AgentId, AgentInfo, CallId, ModelRoute, Plan, TaskId, TaskInfo, TaskProgress, ToastLevel,
};

use crate::output::ToolError;
use crate::read_delivery::{ReadSource, ReadVersion};

/// Everything a tool may ask the core for. Implemented by `pled-harness-core`.
#[async_trait]
pub trait ToolHost: Send + Sync {
    /// Ask the user (or the mode) whether the call may proceed. The host applies the
    /// permission matrix and the `AllowSession` cache before prompting. The returned
    /// [`PermissionOutcome`] carries the reason whenever a `Deny` was decided by
    /// policy or the environment rather than by the user's refusal.
    async fn request_permission(&self, draft: PermissionDraft) -> PermissionOutcome;

    /// Ask the user a question and wait for the answer. The turn blocks exactly
    /// as it does for a permission prompt; a dismissed question comes back as a
    /// cancelled answer rather than hanging.
    async fn ask_question(
        &self,
        call_id: &CallId,
        header: String,
        question: String,
        options: Vec<pled_harness_types::QuestionOption>,
        multi_select: bool,
    ) -> Result<pled_harness_types::QuestionAnswer, ToolError>;

    // --- scheduling (owner = session) ---
    /// Register a scheduled prompt. The schedule is validated here, so an
    /// unusable expression is an error the model can correct rather than a job
    /// that silently never fires.
    async fn add_cron_job(
        &self,
        name: String,
        schedule: pled_harness_types::CronSchedule,
        prompt: String,
    ) -> Result<pled_harness_types::CronJob, ToolError>;
    fn list_cron_jobs(&self) -> Vec<pled_harness_types::CronJob>;
    async fn remove_cron_job(&self, id: &pled_harness_types::CronJobId) -> Result<(), ToolError>;

    /// Start watching a condition. The monitor belongs to the session and stops
    /// with it; it fires at most once and then stops polling.
    fn add_monitor(
        &self,
        label: String,
        condition: pled_harness_types::MonitorCondition,
        poll_interval_secs: Option<u64>,
    ) -> Result<pled_harness_types::MonitorInfo, ToolError>;
    fn list_monitors(&self) -> Vec<pled_harness_types::MonitorInfo>;
    fn stop_monitor(&self, id: &pled_harness_types::MonitorId) -> Result<(), ToolError>;

    // --- background tasks (owner = session) ---
    /// Start a task (see [`SpawnedTask::start`]). A foreground task comes with
    /// its guard, created before any await of the host, so a call dropped
    /// while the host records the task still hands it over.
    async fn spawn_task(&self, spec: TaskSpec) -> Result<SpawnedTask, ToolError>;
    fn task_info(&self, task: &TaskId) -> Option<TaskInfo>;
    fn list_tasks(&self) -> Vec<TaskInfo>;
    /// Wait, as the call that owns the task's foreground, until the task ends,
    /// `timeout` elapses, or (when `return_on_progress`) its progress changes.
    /// `Finished` makes the caller the one that reports the output: no
    /// `<task_finished>` notice follows. Any other outcome leaves the task
    /// backgrounded, and its end arrives as that notice; a dropped wait is the
    /// caller's guard's to settle.
    async fn wait_task(
        &self,
        task: &TaskId,
        timeout: Duration,
        return_on_progress: bool,
    ) -> WaitOutcome;
    async fn kill_task(&self, task: &TaskId) -> Result<(), ToolError>;
    /// Last `lines` lines of the spooled output.
    async fn task_tail(&self, task: &TaskId, lines: usize) -> Result<Vec<String>, ToolError>;
    /// The task's output as the exec buffer holds it — the first and the last
    /// bytes with a `[... N bytes omitted ...]` marker between them when the
    /// middle was dropped — cut head+tail to `max_chars`.
    async fn task_output(&self, task: &TaskId, max_chars: usize) -> Result<String, ToolError>;
    fn report_task_progress(&self, task: &TaskId, progress: TaskProgress) -> Result<(), ToolError>;

    // --- subagents (depth 1) ---
    async fn spawn_agent(&self, spec: AgentSpec) -> Result<AgentId, ToolError>;
    fn agent_info(&self, agent: &AgentId) -> Option<AgentInfo>;
    /// Whether the spawned agent can do more than talk to its parent.
    fn agent_has_work_tools(&self, _agent: &AgentId) -> Option<bool> {
        None
    }
    fn list_agents(&self) -> Vec<AgentInfo>;
    /// Named subagent types the `agent` tool may spawn: discovered fresh from
    /// `agents/*.md` files on each call (spawn/list are rare), project dir
    /// first so it shadows the global one on a name clash.
    fn agent_kinds(&self) -> Vec<AgentKindDef>;
    /// Resolve a `provider/model` route — or a bare model on the default
    /// provider — against the session's provider registry.
    fn parse_model_route(&self, s: &str) -> Option<ModelRoute>;
    /// Every model the session's providers list — the model picker's data,
    /// catalog-cached. Empty when the host has no catalog.
    async fn list_models(&self) -> Vec<pled_harness_types::ModelInfo> {
        Vec::new()
    }
    /// Filter suggestions only. Resolve explicit choices against the full
    /// catalog so a hidden match never silently selects a different model.
    fn retain_agent_models(&self, _models: &mut Vec<pled_harness_types::ModelInfo>) {}
    /// The session's skills (its project skill dirs over the global ones).
    /// `None` leaves the `skill` tool on the registry it was built with.
    fn skills(&self) -> Option<Arc<pled_harness_skills::SkillRegistry>> {
        None
    }
    async fn stop_agent(&self, agent: &AgentId) -> Result<(), ToolError>;
    /// The caller's subagent `agent`, if the user stopped it: resuming it
    /// takes the user's say-so ([`Self::ask_question`]), passed as `consent`
    /// to [`Self::continue_agent`] or [`Self::send_to_agent`].
    fn user_stop(&self, _agent: &AgentId) -> Option<UserStop> {
        None
    }
    /// Re-drive a `Stopped` agent: appends a resume nudge to its retained
    /// history and starts a fresh turn. Errors while the agent is still running
    /// or already in a terminal state, and for one the user stopped unless
    /// `consent` is the [`UserStop::stop`] the user agreed to lift.
    async fn continue_agent(&self, agent: &AgentId, consent: Option<u64>) -> Result<(), ToolError>;
    /// Orchestrator → subagent: ask for a brief status. Delivered to the subagent as a
    /// `<status_request>` injection at its next step; it answers with `report_status`.
    fn request_agent_status(&self, agent: &AgentId) -> Result<(), ToolError>;
    /// Subagent → parent: a short status line, delivered as `<agent_status>` at the
    /// parent's next step.
    fn report_status(&self, text: String) -> Result<(), ToolError>;
    /// Orchestrator → its own subagent. A running subagent gets the message as
    /// an `<orchestrator_message>` at its next step; one blocked in
    /// `ask_parent` gets it as the answer; one that has ended is resumed with
    /// it. A failed subagent cannot be resumed and is an error, and so is one
    /// the user stopped unless `consent` is the [`UserStop::stop`] the user
    /// agreed to lift.
    async fn send_to_agent(
        &self,
        agent: &AgentId,
        message: String,
        consent: Option<u64>,
    ) -> Result<SendOutcome, ToolError>;
    /// Fusion lead → its sidekick: start it on `task`, continue it with `task`, or
    /// answer its open question with `task`. The text is what the lead reads
    /// back. Only a session in Fusion mode supports it.
    async fn delegate(&self, _task: String) -> Result<String, ToolError> {
        Err(ToolError::invalid("Fusion is not active in this session"))
    }
    /// Subagent → orchestrator: deliver the question as `<agent_question>` and
    /// wait until the orchestrator answers it with `agent send` or completes a
    /// turn without doing so. A stop ends the wait as `Cancelled`.
    async fn ask_parent(
        &self,
        call_id: &CallId,
        question: String,
    ) -> Result<ParentReply, ToolError>;

    // --- plan ---
    fn plan(&self) -> Plan;
    fn set_plan(&self, plan: Plan);

    // --- context economy ---
    /// Record a `context` hint; the reply is the model-facing confirmation. Hosts
    /// without an economy refuse it.
    fn context_hint(&self, _hint: ContextHint) -> Result<String, ToolError> {
        Err(ToolError::invalid("context hints are not available here"))
    }

    /// Whether `bash` runs a lone `cat FILE` as `read` and points a lone `grep`/`find`… at
    /// the dedicated tool (`[exec].intercept_commands`).
    fn intercept_plain_commands(&self) -> bool {
        true
    }

    /// Whether `path` is exactly a file the user attached to this conversation and the calling
    /// agent may rely on that (the main agent only; a folder grants nothing, nor does a
    /// subagent inherit). Attaching is their consent to have it read, so the read-only tools
    /// (`read`, `grep`) tell the host the call is about an attached file
    /// (`PermissionDraft::user_attached`) and the host turns the secret-file prompt into an
    /// allow, after its deny rules and Plan mode. Writes and `bash` never ask this.
    fn path_attached(&self, _path: &Path) -> bool {
        false
    }

    /// The folder where files remote clients uploaded are kept, when this host keeps any: a
    /// `read` of a path in it that is gone says the upload is no longer stored.
    fn upload_root(&self) -> Option<PathBuf> {
        None
    }

    /// How the calling agent's model edits files (its tier profile): a failed `edit`
    /// tells a model that should fall back to `write` to do so.
    fn edit_format(&self) -> pled_harness_types::EditFormat {
        pled_harness_types::EditFormat::StrReplace
    }

    /// Whether the calling agent's model accepts attached images (used by PDF reading to
    /// decide whether scanned pages can be rendered as images or need a non-vision error).
    async fn supports_vision(&self) -> bool {
        true
    }

    /// Change the calling agent's reasoning effort mid-conversation (`AutoEffortMode::SelfTool`).
    async fn set_effort(
        &self,
        _effort: pled_harness_types::Effort,
        _reason: Option<String>,
    ) -> Result<String, ToolError> {
        Err(ToolError::invalid(
            "dynamic effort switching is not available here",
        ))
    }

    // --- UI ---
    /// Stream a bounded preview of in-progress output to the transcript row.
    fn emit_preview(&self, call_id: &CallId, preview: String);
    /// Emit a user-visible notice in the session transcript.
    fn emit_notice(&self, level: ToastLevel, text: String);

    /// A call whose future was dropped (the turn was interrupted) after its effect
    /// became certain — `write`/`edit`/`multi_edit` finish a write they started —
    /// says here what really happened, so the calling agent reads it at its next
    /// step instead of believing the call's "cancelled". No turn is started for it.
    fn report_landed(&self, _text: String) {}

    // --- file ledger (owner = session): agents share one working tree ---
    // Defaults do nothing, so hosts without a ledger (tests) behave as before.

    /// Serialize writers: lock `paths` (deduplicated, in a fixed order) until the
    /// returned lock drops. `read`, `write`, `edit` and `multi_edit` take it before
    /// reading the file, so check + write happen under it.
    async fn ledger_lock(&self, _paths: &[PathBuf]) -> WriteLock {
        WriteLock::unlocked()
    }

    /// Decide whether `agent` may replace `current` (`None` = the file does not exist)
    /// with `proposed` (`None` = the edit could not be applied; the host only explains
    /// what changed since the agent's read). `Err` carries the model-facing rejection.
    async fn ledger_check(
        &self,
        _agent: &AgentId,
        _path: &Path,
        _intent: WriteIntent,
        _current: Option<&str>,
        _proposed: Option<&str>,
    ) -> Result<LedgerPass, ToolError> {
        Ok(LedgerPass::default())
    }

    /// Capture the source under the path lock, without confirming any lines yet.
    async fn ledger_snapshot(
        &self,
        _agent: &AgentId,
        _path: &Path,
        _source: ReadSource<'_>,
    ) -> Option<ReadVersion> {
        None
    }

    /// The final output retained these merged, 0-based ranges of this version.
    fn ledger_confirm_read(
        &self,
        _agent: &AgentId,
        _version: ReadVersion,
        _lines: &[Range<usize>],
    ) {
    }

    /// Generate an image or video using the host's configured media providers.
    async fn generate_media(
        &self,
        _req: ToolMediaRequest,
    ) -> Result<pled_harness_types::media::MediaGenResult, String> {
        Err("media generation is not enabled in this host".to_string())
    }

    /// Default scope for `memory` tool writes when the caller omits or empties `scope`.
    fn default_memory_scope(&self) -> pled_harness_types::MemoryDefaultScope {
        pled_harness_types::MemoryDefaultScope::Project
    }

    /// `agent` wrote `content` to `path` (after a passing [`Self::ledger_check`]).
    async fn ledger_record_write(&self, _agent: &AgentId, _path: &Path, _content: &str) {}

    /// Acquire a scoped file borrow (`&` shared / `&mut` exclusive) until the returned
    /// guard drops. `Err` carries an actionable conflict hint naming the holder.
    #[allow(clippy::too_many_arguments)]
    async fn ledger_acquire_borrow(
        &self,
        _agent: &AgentId,
        _path: &Path,
        _mode: BorrowMode,
        _glob: Option<&str>,
        _symbol: Option<&str>,
        _current: Option<&str>,
        _proposed: Option<&str>,
    ) -> Result<WriteLock, ToolError> {
        Ok(WriteLock::unlocked())
    }

    /// Check whether a `bash` command's static write targets conflict with active
    /// `&mut` borrows held by other agents.
    async fn ledger_check_bash(
        &self,
        _agent: &AgentId,
        _command: &str,
        _cwd: &Path,
    ) -> Result<(), ToolError> {
        Ok(())
    }

    /// Return a compact delta when `agent` already read `path` cleanly and `text`
    /// changed by a small edit relative to its base snapshot.
    async fn ledger_delta_read(
        &self,
        _agent: &AgentId,
        _path: &Path,
        _text: &str,
        _anchors: bool,
    ) -> Option<DeltaRead> {
        None
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod host_tests;
