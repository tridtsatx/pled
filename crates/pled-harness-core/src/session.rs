//! `Session`: one conversation with a main agent and its subagents.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{
    AgentId, AgentInfo, CallId, Config, ModelFlags, Plan, SessionId, SessionMeta, SessionSnapshot,
    TaskInfo, TurnId, UsageTotals,
};

use crate::CoreError;
use crate::agent::{Agent, TurnGuard};
use crate::permissions::PermissionState;
use crate::transcript::EventSink;

mod agent_page;
mod agents;
mod detach;
mod fork;
mod interaction;
mod interrupt;
mod recovery;
mod settings;
mod submit;

const MAX_RECOVERY_ADMISSIONS: usize = 256;

fn optimistic_snapshot<T>(events: &EventSink, mut read: impl FnMut(u64) -> T) -> T {
    let mut attempts = 0;
    loop {
        let seq_before = events.last_seq();
        let state = read(seq_before);
        let seq_after = events.last_seq();
        if seq_before == seq_after || attempts >= 16 {
            return state;
        }
        attempts += 1;
        std::thread::yield_now();
    }
}

/// Take every agent's turn lock, holding them all until the returned guards
/// drop. A running turn owns its agent's lock, and a turn can call back into
/// `submit_lock` (spawning a subagent is a tool call), so the only order these
/// locks may be taken in is the one the turn already holds: turn lock first,
/// `submit_lock` second. `agents` must come from the `AgentId`-ordered map so
/// two callers locking the same session cannot cross.
pub(crate) async fn lock_turns(agents: &[Arc<Agent>]) -> Vec<TurnGuard> {
    let mut guards = Vec::with_capacity(agents.len());
    for agent in agents {
        guards.push(agent.turn_lock.lock().await);
    }
    guards
}

pub struct Session {
    pub id: SessionId,
    pub meta: RwLock<SessionMeta>,
    /// Main agent plus subagents, insertion order = spawn order.
    pub agents: RwLock<BTreeMap<AgentId, Arc<Agent>>>,
    pub(crate) agent_aliases: std::sync::Mutex<HashMap<AgentId, Arc<Agent>>>,
    pub plan: RwLock<Plan>,
    pub usage: RwLock<UsageTotals>,
    pub permissions: PermissionState,
    /// Questions the model asked and is waiting on.
    pub questions: crate::questions::QuestionState,
    pub events: EventSink,
    pub tasks: Arc<TaskManager>,
    pub store: Store,
    pub submit_lock: tokio::sync::Mutex<()>,
    pub(crate) closed: AtomicBool,
    pub(crate) beginner_mode: AtomicBool,
    pub(crate) recovery_admissions: std::sync::Mutex<VecDeque<(AgentId, String)>>,
    pub config: Arc<Config>,
    pub providers: Arc<ProviderRegistry>,
    /// Built-in + MCP tools available in this session (subagents get subsets).
    pub tools: RwLock<ToolRegistry>,
    pub mcp: Arc<McpPool>,
    pub plugins: Arc<pled_harness_plugin::PluginHost>,
    pub app_version: String,
    /// The project's skill dirs layered over the daemon's registry, rebuilt
    /// when a `SKILL.md` under them changes (see `SkillOverlay`).
    pub skills: pled_harness_skills::SkillOverlay,
    /// Cron jobs and monitors of this session. Dropping the session stops them.
    pub scheduler: Arc<crate::schedule::Scheduler>,
    /// Who read and wrote which file version (in memory; see `crate::ledger`).
    pub ledger: crate::ledger::FileLedger,
    /// Serializes model and effort mutations so concurrent `SetModel` + `SetEffort`
    /// cannot interleave and leave an unsupported effort behind.
    pub(crate) settings_lock: tokio::sync::Mutex<()>,
    /// Catalog efforts per model route (cap 32; see `session_efforts`).
    pub(crate) efforts_cache: crate::session_efforts::EffortsCache,
    /// Per-route user flags (`zdr_capable`, `favorite`) loaded from `prefs.toml`
    /// at session open; `SetModelFlag` updates this copy, the client persists it.
    pub model_flags: RwLock<HashMap<String, ModelFlags>>,
    /// Clone of `Core::global_events` (shared seq + channel): how a session
    /// publishes `Event::SessionStatus` to clients attached to other sessions.
    pub global_events: EventSink,
    pub(crate) idle_watch: crate::core::IdleWatch,
    /// Refresh state of the branch mark (`meta.git_branch`/`git_dirty`).
    pub(crate) git_mark: crate::git_mark::GitMark,
    /// What the Fusion switching rules track (`crate::fusion`); idle outside Fusion mode.
    pub(crate) fusion_team: crate::fusion::Team,
    /// Ordered, coalescing persistence of the plan and the meta snapshot.
    pub(crate) plan_write: crate::latest_write::LatestWrite,
    pub(crate) meta_write: crate::latest_write::LatestWrite,
    /// Where remote clients' uploads live (`crate::uploads`), for the tools' "no longer
    /// stored" answer; `None` for a session built without a data directory.
    pub(crate) uploads_root: Option<std::path::PathBuf>,
}

impl Session {
    /// Live subagents (non-main), counted under one read lock without cloning.
    pub fn live_subagents(&self) -> usize {
        self.agents
            .read()
            .map(|a| {
                a.iter()
                    .filter(|(id, agent)| !id.is_main() && agent.status().is_live())
                    .count()
            })
            .unwrap_or(0)
    }

    /// Refuse to make one more subagent live past `agents.max_live`: every live
    /// agent holds its history, transcript and tools, and runs model calls of
    /// its own. Checked under `submit_lock` by spawn, detach, `continue` and
    /// `rpc::resume`, so two of them cannot both take the last slot.
    pub(crate) fn check_live_cap(&self) -> Result<(), CoreError> {
        let max = self.config.agents.max_live;
        if self.live_subagents() >= max {
            return Err(CoreError::Invalid(format!(
                "maximum live subagents ({max}) reached: wait for one to finish or stop one \
                 (`agents.max_live`)"
            )));
        }
        Ok(())
    }

    pub fn main_agent(&self) -> Option<Arc<Agent>> {
        self.agents.read().ok()?.get(&AgentId::main()).cloned()
    }

    pub fn agent(&self, id: &AgentId) -> Option<Arc<Agent>> {
        self.agents.read().ok()?.get(id).cloned()
    }

    /// The transcript row `call` is drawing into, while it is still running.
    /// Output arriving after the call finished has nowhere to go: its result
    /// already replaced the live preview.
    pub(crate) fn running_tool_call_seq(&self, agent: &AgentId, call: &CallId) -> Option<u64> {
        let agent = self.agent_for_host(agent)?;
        let transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
        transcript.running_tool_call_seq(call)
    }

    pub(crate) fn agent_for_host(&self, id: &AgentId) -> Option<Arc<Agent>> {
        self.agent(id).or_else(|| {
            self.agent_aliases
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(id)
                .cloned()
        })
    }

    pub(crate) fn alias_agent(&self, id: AgentId, agent: Arc<Agent>) {
        self.agent_aliases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, agent);
    }

    pub fn agent_infos(&self) -> Vec<AgentInfo> {
        self.agents
            .read()
            .map(|a| a.values().map(|agent| agent.info()).collect())
            .unwrap_or_default()
    }

    pub fn meta(&self) -> SessionMeta {
        self.meta
            .read()
            .map(|m| m.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }

    pub fn tasks_of_session(&self) -> Vec<TaskInfo> {
        self.tasks.list(Some(&self.id))
    }

    /// Running work, or an enabled cron job that needs this daemon to fire.
    /// Keeps the idle-timeout and eviction from dropping a scheduled session.
    pub fn is_busy(&self) -> bool {
        self.has_running_work() || self.scheduler.jobs().iter().any(|job| job.enabled)
    }

    /// Work a daemon exit would destroy: a running turn or live subagent, a
    /// running task, or a live monitor (monitors are not persisted). Cron jobs
    /// are not counted: they are stored, and a starting daemon brings their
    /// sessions back (`Core::restore_scheduled_sessions`). What a graceful
    /// shutdown waits for.
    pub fn has_running_work(&self) -> bool {
        !self.running_work().is_none()
    }

    /// [`Self::has_running_work`], counted.
    pub fn running_work(&self) -> pled_harness_types::RunningWork {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let turns = self
            .agents
            .read()
            .map(|a| {
                a.values()
                    .filter(|agent| agent.is_running() || agent.status().is_active())
                    .count()
            })
            .unwrap_or(0);
        let monitors = self.scheduler.live_monitor_count();
        let tasks = self
            .tasks_of_session()
            .iter()
            .filter(|t| t.status == pled_harness_types::TaskStatus::Running)
            .count();
        let (turns, tasks, monitors) = (count(turns), count(tasks), count(monitors));
        pled_harness_types::RunningWork {
            sessions: u32::from(turns > 0 || tasks > 0 || monitors > 0),
            turns,
            tasks,
            monitors,
        }
    }

    pub fn has_live_work(&self) -> bool {
        if self.is_busy() {
            return true;
        }
        !self.permissions.pending().is_empty() || !self.questions.pending().is_empty()
    }

    /// The slot-badge status this session would show right now:
    /// `NeedsInput` while a permission or question is waiting, `Working` while
    /// any agent holds a turn, `Done` once everything went quiet. `Idle` is
    /// never produced here — it is the client's resting state, not a
    /// transition the daemon reports.
    fn session_status_kind(&self) -> pled_harness_types::SessionStatusKind {
        use pled_harness_types::SessionStatusKind as Kind;
        if !self.permissions.pending().is_empty() || !self.questions.pending().is_empty() {
            return Kind::NeedsInput;
        }
        let any_running = self
            .agents
            .read()
            .map(|agents| {
                agents
                    .get(&AgentId::main())
                    .is_some_and(|agent| agent.is_running())
                    || agents
                        .iter()
                        .filter(|(id, _)| !id.is_main())
                        .any(|(_, agent)| agent.is_running())
            })
            .unwrap_or(false);
        if any_running {
            Kind::Working
        } else {
            Kind::Done
        }
    }

    /// Publish the current slot-badge status on the daemon-wide stream so
    /// clients attached to another session see the transition. Called at every
    /// seam that can flip it: turn start/end, permission/question ask and
    /// resolve. Recomputing from live state (rather than trusting the caller's
    /// intent) keeps a resolve correct while other asks stay pending.
    pub fn emit_session_status(&self) {
        self.global_events
            .emit(pled_harness_types::Event::SessionStatus {
                session: self.id.clone(),
                status: self.session_status_kind(),
            });
        self.idle_watch.notify(self);
    }

    pub(crate) fn publish_monitor(&self, info: pled_harness_types::MonitorInfo) {
        let terminal = info.status.is_terminal();
        self.events
            .emit(pled_harness_types::Event::MonitorUpdated(info));
        if terminal && self.scheduler.live_monitor_count() == 0 {
            self.idle_watch.notify(self);
        }
    }

    pub fn set_plan(&self, plan: Plan) {
        if let Ok(mut p) = self.plan.write() {
            *p = plan.clone();
        }
        let store = self.store.clone();
        let session_id = self.id.clone();
        let saved = plan.clone();
        self.plan_write.put("plan", &self.id, async move {
            store.save_plan(&session_id, &saved).await
        });
        self.events
            .emit(pled_harness_types::Event::PlanUpdated(plan));
    }

    /// Everything a client needs to render from scratch (main agent transcript tail
    /// of `session.history_page` items).
    pub fn snapshot(&self) -> SessionSnapshot {
        self.snapshot_window(None, None)
    }

    /// Snapshot with an optional chunk size and inclusive `after_item_seq` delta anchor.
    pub fn snapshot_window(
        &self,
        history_limit: Option<u32>,
        after_item_seq: Option<u64>,
    ) -> SessionSnapshot {
        // A few small files, read once per snapshot rather than on every retry below.
        let meta = self.meta();
        let instructions =
            crate::prompt::session_instructions_info(&self.config, &meta.cwd, &meta.model.model);
        let limit = history_limit
            .map(|n| n.clamp(1, pled_harness_types::MAX_HISTORY_PAGE) as usize)
            .unwrap_or(self.config.session.history_page as usize);
        optimistic_snapshot(&self.events, |seq| {
            let main = self.main_agent();
            let (transcript, has_more_history) = main
                .as_ref()
                .map(|m| match after_item_seq {
                    Some(since) => m.transcript_delta_or_tail(since, limit),
                    None => m.transcript_tail(None, limit),
                })
                .unwrap_or_default();
            let active_turn = main.as_ref().and_then(|agent| agent.current_turn());
            let terminal_turn = main.as_ref().and_then(|agent| agent.terminal_turn());
            let terminal_error = main.as_ref().and_then(|agent| agent.terminal_error());
            let turn_active = active_turn.is_some();
            let (agents, next_agent) = self.agent_page(None);
            SessionSnapshot {
                pending_questions: self.questions.pending(),
                cron_jobs: self.scheduler.jobs(),
                monitors: self.scheduler.monitors(),
                instructions: instructions.clone(),
                meta: self.meta(),
                agents,
                next_agent,
                plan: self.plan.read().unwrap_or_else(|p| p.into_inner()).clone(),
                tasks: self.tasks_of_session(),
                usage: self.usage.read().unwrap_or_else(|p| p.into_inner()).clone(),
                transcript,
                has_more_history,
                pending_permissions: self.permissions.pending(),
                turn_active,
                active_turn,
                terminal_turn,
                terminal_error,
                seq,
            }
        })
    }

    /// Recompute `UsageTotals` after a turn and emit `UsageUpdated`.
    pub async fn record_usage(
        &self,
        agent: &AgentId,
        turn_id: &TurnId,
        turn: u32,
        usage: pled_harness_types::Usage,
        context_tokens: u32,
    ) -> Result<(), CoreError> {
        let agent_ref = self.agent_for_host(agent);
        let route = agent_ref
            .as_ref()
            .map(|agent| agent.info().model)
            .unwrap_or_else(|| self.meta().model);
        let mut entry = agent_ref
            .as_ref()
            .map_or_else(Default::default, |a| a.take_live_usage());
        if entry.route.is_none() {
            entry.route = Some(route.clone());
        }
        let remainder = usage.saturating_sub(entry.usage);
        // A total with no request boundaries has neither a known route nor a tier.
        // Never invent a call on the agent's current model.
        if !remainder.is_empty() {
            let call = self.measure_call(
                &route,
                remainder,
                "unattributed",
                false,
                crate::measurements::Observation {
                    duration: None,
                    estimated: true,
                    transport: "unknown",
                },
            );
            entry.add_measured(remainder, call);
        }
        if !self
            .store
            .record_usage_entry(&self.id, agent, turn, turn_id.as_str().to_owned(), entry)
            .await?
        {
            return Ok(());
        }
        {
            let mut u = self.usage.write().unwrap_or_else(|p| p.into_inner());
            u.add_request(&remainder, None, false);
            u.turns = u.turns.saturating_add(1);
            // The gauge describes the main agent's context (`UsageTotals`):
            // a subagent's turn adds to the totals, not to the meter. Its
            // denominator is the window compaction measures against.
            if agent.is_main() {
                u.context_tokens = context_tokens;
                u.context_window = Some(crate::compaction::context_window(self, &route));
            }
            u.mark_activity(pled_harness_types::now_ms());
            self.events
                .emit(pled_harness_types::Event::UsageUpdated(u.clone()));
        }

        if let Some(a) = agent_ref {
            if let Ok(mut info) = a.info.write() {
                info.tokens_in = info.tokens_in.saturating_add(remainder.input_tokens);
                info.tokens_out = info.tokens_out.saturating_add(remainder.output_tokens);
            }
            let info = a.info();
            self.events
                .emit(pled_harness_types::Event::AgentUpdated(info.clone()));
            self.store
                .upsert_agent(&self.id, &info, a.prompt().as_deref())
                .await?;
        }

        Ok(())
    }

    /// Persist meta (`updated_at` bumped) and emit `SessionUpdated`.
    pub fn touch(&self) {
        let meta = {
            let mut m = self.meta.write().unwrap_or_else(|p| p.into_inner());
            m.updated_at_ms = pled_harness_types::now_ms();
            m.clone()
        };
        let store = self.store.clone();
        let saved = meta.clone();
        self.meta_write.put("meta", &self.id, async move {
            store.upsert_session(&saved).await
        });
        self.events
            .emit(pled_harness_types::Event::SessionUpdated(meta));
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
pub(crate) mod session_tests;
