//! `ToolHost` implementation: the session as seen by tools.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_exec::TaskSpec;
use pled_harness_tools::host::{
    AgentKindDef, BorrowMode, DeltaRead, PermissionDraft, PermissionOutcome, ToolMediaRequest,
};
use pled_harness_tools::read_delivery::{ReadSource, ReadVersion};
use pled_harness_tools::{
    AgentSpec, LedgerPass, ParentReply, SendOutcome, SpawnedTask, ToolError, ToolHost, WaitOutcome,
    WriteIntent, WriteLock,
};
use pled_harness_types::{
    AgentId, AgentInfo, CallId, ModelRoute, Plan, TaskId, TaskInfo, TaskProgress, ToastLevel,
};

use crate::agent::Agent;
use crate::session::Session;

mod permission;
mod questions;
mod routes;
mod tasks;

pub(crate) use routes::restricted_subagent_denial;

pub struct SessionHost {
    pub session: Arc<Session>,
    /// The agent making the calls (its mode/tools decide the gate).
    pub agent: AgentId,
}

impl SessionHost {
    fn owner_agent(&self) -> Option<Arc<Agent>> {
        self.session.agent_for_host(&self.agent)
    }

    fn owner_id(&self) -> AgentId {
        self.owner_agent()
            .map(|agent| agent.id())
            .unwrap_or_else(|| self.agent.clone())
    }

    fn task_info(&self, task: &TaskId) -> Option<TaskInfo> {
        self.session
            .tasks
            .info(task)
            .filter(|info| info.session == self.session.id)
    }
}

#[async_trait]
impl ToolHost for SessionHost {
    fn intercept_plain_commands(&self) -> bool {
        self.session.config.exec.intercept_commands
    }

    /// The user attached the file to a message of the conversation they hold with the main
    /// agent: a subagent works on a task it was given and does not inherit that consent.
    fn path_attached(&self, path: &std::path::Path) -> bool {
        self.agent.is_main() && self.session.path_attached(path)
    }

    fn upload_root(&self) -> Option<std::path::PathBuf> {
        self.session.uploads_root.clone()
    }

    fn edit_format(&self) -> pled_harness_types::EditFormat {
        self.owner_agent()
            .map(|agent| self.session.profile_pin(&agent).edit)
            .unwrap_or(pled_harness_types::EditFormat::StrReplace)
    }

    async fn supports_vision(&self) -> bool {
        let route = self
            .owner_agent()
            .map(|agent| agent.info().model)
            .unwrap_or_else(|| self.session.meta().model);
        match self.session.providers.resolve(&route).await {
            Ok(provider) => provider.model_info(&route.model).supports_vision,
            Err(_) => false,
        }
    }

    async fn set_effort(
        &self,
        effort: pled_harness_types::Effort,
        reason: Option<String>,
    ) -> Result<String, ToolError> {
        if self.session.meta().auto_effort != pled_harness_types::AutoEffortMode::SelfTool {
            return Err(ToolError::invalid(
                "auto effort self-adjustment is disabled for this session",
            ));
        }
        let agent = self
            .owner_agent()
            .ok_or_else(|| ToolError::invalid("calling agent no longer exists"))?;
        let route = agent.info().model;
        let provider = self
            .session
            .providers
            .resolve(&route)
            .await
            .map_err(|e| ToolError::invalid(e.to_string()))?;
        let Some(wire) = provider.effort_update_wire(&route.model) else {
            return Err(ToolError::invalid(format!(
                "model {route} does not support cache-safe mid-conversation effort updates"
            )));
        };
        let clamped = self.session.clamp_effort_for(&route, effort).await;
        if agent.id().is_main() {
            self.session.set_effort(clamped).await;
        } else {
            let info = {
                let mut info = agent.info.write().unwrap_or_else(|p| p.into_inner());
                info.effort = clamped;
                info.clone()
            };
            self.session.publish_agent(&agent, info).await;
        }
        let timing = if wire.applies_next_user_turn() {
            "next user turn"
        } else {
            "next step"
        };
        let clamped_note = if clamped != effort {
            format!(" (clamped from {effort})")
        } else {
            String::new()
        };
        let reason_note = reason.map(|r| format!(": {r}")).unwrap_or_default();
        Ok(format!(
            "Reasoning effort set to {clamped}{clamped_note} (takes effect on {timing}){reason_note}."
        ))
    }

    async fn request_permission(&self, draft: PermissionDraft) -> PermissionOutcome {
        self.request_permission_inner(draft, false).await
    }

    async fn ask_question(
        &self,
        call_id: &pled_harness_types::CallId,
        header: String,
        question: String,
        options: Vec<pled_harness_types::QuestionOption>,
        multi_select: bool,
    ) -> Result<pled_harness_types::QuestionAnswer, ToolError> {
        self.ask_question_inner(call_id, header, question, options, multi_select)
            .await
    }

    async fn add_cron_job(
        &self,
        name: String,
        schedule: pled_harness_types::CronSchedule,
        prompt: String,
    ) -> Result<pled_harness_types::CronJob, ToolError> {
        let job = self
            .session
            .scheduler
            .add_job(name, schedule, prompt, pled_harness_types::time::now_ms())
            .map_err(|e| ToolError::invalid(e.to_string()))?;
        if let Err(e) = self
            .session
            .store
            .upsert_cron_job(&self.session.id, &job)
            .await
        {
            log::warn!("failed to persist cron job {}: {e}", job.id);
        }
        self.session
            .events
            .emit(pled_harness_types::Event::CronUpdated(job.clone()));
        Ok(job)
    }

    fn list_cron_jobs(&self) -> Vec<pled_harness_types::CronJob> {
        self.session.scheduler.jobs()
    }

    async fn remove_cron_job(&self, id: &pled_harness_types::CronJobId) -> Result<(), ToolError> {
        self.session
            .scheduler
            .remove_job(id)
            .map_err(|e| ToolError::invalid(e.to_string()))?;
        if let Err(e) = self.session.store.delete_cron_job(id).await {
            log::warn!("failed to delete cron job {id}: {e}");
        }
        self.session
            .events
            .emit(pled_harness_types::Event::CronRemoved(id.clone()));
        Ok(())
    }

    fn add_monitor(
        &self,
        label: String,
        condition: pled_harness_types::MonitorCondition,
        poll_interval_secs: Option<u64>,
    ) -> Result<pled_harness_types::MonitorInfo, ToolError> {
        let info = self
            .session
            .scheduler
            .add_monitor(
                label,
                condition,
                poll_interval_secs,
                pled_harness_types::time::now_ms(),
            )
            .map_err(|e| ToolError::invalid(e.to_string()))?;
        self.session.publish_monitor(info.clone());
        Ok(info)
    }

    fn list_monitors(&self) -> Vec<pled_harness_types::MonitorInfo> {
        self.session.scheduler.monitors()
    }

    fn stop_monitor(&self, id: &pled_harness_types::MonitorId) -> Result<(), ToolError> {
        let info = self
            .session
            .scheduler
            .stop_monitor(id)
            .map_err(|e| ToolError::invalid(e.to_string()))?;
        self.session.publish_monitor(info);
        Ok(())
    }

    async fn spawn_task(&self, spec: TaskSpec) -> Result<SpawnedTask, ToolError> {
        self.spawn_task_inner(spec).await
    }

    fn task_info(&self, task: &TaskId) -> Option<TaskInfo> {
        self.task_info(task)
    }

    fn list_tasks(&self) -> Vec<TaskInfo> {
        self.session.tasks_of_session()
    }

    async fn wait_task(
        &self,
        task: &TaskId,
        timeout: Duration,
        return_on_progress: bool,
    ) -> WaitOutcome {
        self.wait_task_inner(task, timeout, return_on_progress)
            .await
    }

    async fn kill_task(&self, task: &TaskId) -> Result<(), ToolError> {
        self.kill_task_inner(task).await
    }

    async fn task_tail(&self, task: &TaskId, lines: usize) -> Result<Vec<String>, ToolError> {
        self.task_tail_inner(task, lines).await
    }

    async fn task_output(&self, task: &TaskId, max_chars: usize) -> Result<String, ToolError> {
        self.task_output_inner(task, max_chars).await
    }

    fn report_task_progress(&self, task: &TaskId, progress: TaskProgress) -> Result<(), ToolError> {
        self.report_task_progress_inner(task, progress)
    }

    async fn spawn_agent(&self, spec: AgentSpec) -> Result<AgentId, ToolError> {
        // `ready` is bounded right here: the whole `agent` call, from its first
        // line to the turn being scheduled. Recorded at the boundary that owns
        // it, which is the only place the number means what its name says.
        let spawn_started = std::time::Instant::now();
        let outcome = self.spawn_agent_inner(spec).await;
        pled_harness_types::record_launch_ready(spawn_started.elapsed(), outcome.is_err());
        outcome
    }

    fn agent_info(&self, agent: &AgentId) -> Option<AgentInfo> {
        self.session.agent_for_host(agent).map(|a| a.info())
    }

    fn agent_has_work_tools(&self, agent: &AgentId) -> Option<bool> {
        let agent = self.session.agent(agent)?;
        let tools = self.session.offered_tools(&agent);
        Some(
            tools
                .names()
                .any(|name| !pled_harness_tools::builtin::SUBAGENT_ONLY.contains(&name)),
        )
    }

    fn list_agents(&self) -> Vec<AgentInfo> {
        self.session.agent_infos()
    }

    /// `<cwd>/.pled/agents` first (project kinds shadow global ones), then the
    /// global `agents/` dir next to `config.toml`. No cache: `spawn`/`list` are
    /// rare and a scan is a directory listing plus small file reads.
    fn agent_kinds(&self) -> Vec<AgentKindDef> {
        let dirs = [
            self.session.meta().cwd.join(".pled").join("agents"),
            pled_harness_config::Paths::discover().agents_dir(),
        ];
        let (kinds, warnings) = pled_harness_tools::host::discover_agent_kinds(&dirs);
        for warning in &warnings {
            log::warn!("{warning}");
        }
        kinds
    }

    fn parse_model_route(&self, s: &str) -> Option<ModelRoute> {
        self.session.providers.parse_route(s)
    }

    /// What a subagent may be started on: the virtual Fusion entry is a pair, not a
    /// model a subagent could run on, so it is not offered.
    async fn list_models(&self) -> Vec<pled_harness_types::ModelInfo> {
        let mut models = self.session.providers.list_all_models().await;
        models.retain(|model| !pled_harness_types::is_fusion_route(&model.route));
        models
    }

    fn retain_agent_models(&self, models: &mut Vec<pled_harness_types::ModelInfo>) {
        if self.session.zdr_active() {
            models.clear();
            return;
        }
        let meta = self.session.meta();
        let no_prompt = meta.mode == pled_harness_types::Mode::Bypass
            || self.session.permissions.auto_denies_prompts();
        self.filter_routes(models, &meta.model, no_prompt);
    }

    fn skills(&self) -> Option<Arc<pled_harness_skills::SkillRegistry>> {
        Some(self.session.skills.current())
    }

    fn request_agent_status(&self, agent: &AgentId) -> Result<(), ToolError> {
        let target = self
            .session
            .agent_for_host(agent)
            .ok_or_else(|| ToolError::failed(format!("agent not found: {agent}")))?;
        let is_live = target
            .info
            .read()
            .map(|info| info.status.is_live())
            .unwrap_or_else(|poisoned| poisoned.into_inner().status.is_live());
        if !is_live {
            return Err(ToolError::failed(format!("agent {agent} is not running")));
        }
        target
            .injections
            .push(crate::inject::Injection::StatusRequest);
        Ok(())
    }

    fn report_status(&self, text: String) -> Result<(), ToolError> {
        let me = self
            .owner_agent()
            .ok_or_else(|| ToolError::failed("agent not found"))?;
        let info = me.info();
        let parent_id = info
            .parent
            .clone()
            .ok_or_else(|| ToolError::invalid("only subagents can report status"))?;
        let parent = self
            .session
            .agent(&parent_id)
            .ok_or_else(|| ToolError::failed("parent agent is gone"))?;
        parent
            .injections
            .push(crate::inject::Injection::AgentStatus { agent: info, text });
        if parent.id().is_main() {
            crate::turn::lifecycle::request_turn(self.session.clone(), parent);
        }
        Ok(())
    }

    async fn send_to_agent(
        &self,
        agent: &AgentId,
        message: String,
        consent: Option<u64>,
    ) -> Result<SendOutcome, ToolError> {
        let me = self
            .owner_agent()
            .ok_or_else(|| ToolError::failed("agent not found"))?;
        crate::rpc::send(&self.session, &me, agent, &message, consent.into()).await
    }

    async fn delegate(&self, task: String) -> Result<String, ToolError> {
        let me = self
            .owner_agent()
            .ok_or_else(|| ToolError::failed("agent not found"))?;
        crate::fusion::delegate(&self.session, &me, &task).await
    }

    async fn ask_parent(
        &self,
        call_id: &CallId,
        question: String,
    ) -> Result<ParentReply, ToolError> {
        let me = self
            .owner_agent()
            .ok_or_else(|| ToolError::failed("agent not found"))?;
        crate::rpc::ask_parent(&self.session, &me, call_id, &question).await
    }

    async fn stop_agent(&self, agent: &AgentId) -> Result<(), ToolError> {
        self.session
            .stop_agent_by(agent, crate::rpc::StopOrigin::Orchestrator)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))
    }

    fn user_stop(&self, agent: &AgentId) -> Option<pled_harness_tools::UserStop> {
        let owner = self.owner_id();
        let agent = self.session.agent(agent)?;
        let info = agent.info();
        if info.parent.as_ref() != Some(&owner) {
            return None;
        }
        let stop = agent.mailbox.user_stop()?;
        Some(pled_harness_tools::UserStop {
            name: info.name,
            stop,
        })
    }

    async fn continue_agent(&self, agent: &AgentId, consent: Option<u64>) -> Result<(), ToolError> {
        // The orchestrator resumes what it stopped; what the user stopped is
        // the user's to resume (the same rule `agent send` follows).
        self.session
            .continue_agent_by(agent, consent.into())
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))
    }

    fn plan(&self) -> Plan {
        self.session
            .plan
            .read()
            .map(|p| p.clone())
            .unwrap_or_default()
    }

    fn set_plan(&self, plan: Plan) {
        // A step marked done is a subtask boundary for the caller's context economy.
        if let Some(agent) = self.owner_agent() {
            crate::economy::on_plan_change(&agent, &self.plan(), &plan);
        }
        self.session.set_plan(plan);
    }

    fn context_hint(&self, hint: pled_harness_tools::ContextHint) -> Result<String, ToolError> {
        let agent = self
            .owner_agent()
            .ok_or_else(|| ToolError::invalid("the calling agent is gone"))?;
        crate::economy::hint(&self.session, &agent, hint)
    }

    fn emit_preview(&self, call_id: &CallId, preview: String) {
        if let Some(agent) = self.owner_agent() {
            let mut transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(item) = transcript.tool_items.get_mut(call_id) {
                if let pled_harness_types::TranscriptKind::ToolCall {
                    preview: ref mut p, ..
                } = item.kind
                {
                    *p = preview;
                }
                let updated = item.clone();
                transcript.upsert(updated.clone());
                drop(transcript);
                self.session
                    .events
                    .emit(pled_harness_types::Event::ItemUpdated(updated));
            }
        }
    }

    fn emit_notice(&self, level: ToastLevel, text: String) {
        if let Some(agent) = self.owner_agent() {
            self.session.emit_notice(&agent, level, text);
        }
    }

    /// Queued like an `agent send` that landed after its call was dropped
    /// (`rpc::landed`): read at the agent's next step, no turn started — the call
    /// was dropped because the user interrupted, and waking the agent would undo that.
    fn report_landed(&self, text: String) {
        if let Some(agent) = self.owner_agent() {
            agent
                .injections
                .push(crate::inject::Injection::SystemNotice(text));
        }
    }

    async fn ledger_lock(&self, paths: &[PathBuf]) -> WriteLock {
        WriteLock::holding(self.session.ledger.lock(paths).await)
    }

    async fn ledger_check(
        &self,
        agent: &AgentId,
        path: &Path,
        intent: WriteIntent,
        current: Option<&str>,
        proposed: Option<&str>,
    ) -> Result<LedgerPass, ToolError> {
        let shown = crate::ledger::shown_path(path, &self.session.meta().cwd);
        self.session
            .ledger
            .check(agent, path, &shown, intent, current, proposed)
            .await
            .map(|note| LedgerPass { note })
            .map_err(ToolError::Failed)
    }

    async fn ledger_snapshot(
        &self,
        agent: &AgentId,
        path: &Path,
        source: ReadSource<'_>,
    ) -> Option<ReadVersion> {
        Some(self.session.ledger.snapshot_read(agent, path, source).await)
    }

    fn ledger_confirm_read(&self, agent: &AgentId, version: ReadVersion, lines: &[Range<usize>]) {
        self.session.ledger.confirm_read(agent, version, lines);
    }

    async fn generate_media(
        &self,
        req: ToolMediaRequest,
    ) -> Result<pled_harness_types::media::MediaGenResult, String> {
        self.generate_media_inner(req).await
    }

    fn default_memory_scope(&self) -> pled_harness_types::MemoryDefaultScope {
        self.session.config.memory.default_scope
    }

    async fn ledger_record_write(&self, agent: &AgentId, path: &Path, content: &str) {
        // Rejections name the writer by its display name.
        let name = self
            .session
            .agent(agent)
            .map(|a| a.info().name)
            .unwrap_or_else(|| agent.to_string());
        self.session
            .ledger
            .record_write(agent, &name, path, content)
            .await;
    }

    async fn ledger_acquire_borrow(
        &self,
        agent: &AgentId,
        path: &Path,
        mode: BorrowMode,
        glob: Option<&str>,
        symbol: Option<&str>,
        current: Option<&str>,
        proposed: Option<&str>,
    ) -> Result<WriteLock, ToolError> {
        self.ledger_acquire_borrow_inner(agent, path, mode, glob, symbol, current, proposed)
            .await
    }

    async fn ledger_check_bash(
        &self,
        agent: &AgentId,
        command: &str,
        cwd: &Path,
    ) -> Result<(), ToolError> {
        self.ledger_check_bash_inner(agent, command, cwd).await
    }

    async fn ledger_delta_read(
        &self,
        agent: &AgentId,
        path: &Path,
        text: &str,
        anchors: bool,
    ) -> Option<DeltaRead> {
        self.ledger_delta_read_inner(agent, path, text, anchors)
            .await
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod host_tests;
