//! Rail state: plan, agents, background tasks, session stats (spec §4, §5).

use std::collections::{HashMap, VecDeque};

use pled_harness_types::{AgentId, AgentInfo, Plan, TaskId, TaskInfo, TurnId, UsageTotals};

use super::session::TurnEndMatch;

#[path = "agent_pages.rs"]
mod agent_pages;

#[derive(Default)]
struct AgentTurnFence {
    active: Option<TurnId>,
    terminal: VecDeque<TurnId>,
}

#[derive(Default)]
pub struct RailState {
    pub plan: Plan,
    /// Scheduled prompts of this session, newest first in creation order.
    pub cron_jobs: Vec<pled_harness_types::CronJob>,
    /// Condition watchers of this session; terminal ones are kept until the next
    /// turn so the reader sees what fired.
    pub monitors: Vec<pled_harness_types::MonitorInfo>,
    /// Sorted by start time, order never changes while displayed (spec §4.3).
    pub agents: Vec<AgentInfo>,
    pub tasks: Vec<TaskInfo>,
    agent_pages: agent_pages::AgentPages,
    agent_index: HashMap<AgentId, usize>,
    /// Which revision of `agents` / `tasks` the index above mirrors.
    agent_index_version: u64,
    agents_version: u64,
    task_index: HashMap<TaskId, usize>,
    task_index_version: u64,
    tasks_version: u64,
    agent_turn_fences: HashMap<AgentId, AgentTurnFence>,
    pub usage: UsageTotals,
}

impl RailState {
    fn rebuild_agent_index(&mut self) {
        self.agent_index.clear();
        self.agent_index.reserve(self.agents.len());
        for (index, agent) in self.agents.iter().enumerate() {
            self.agent_index.insert(agent.id.clone(), index);
        }
        self.agent_index_version = self.agents_version;
    }

    fn rebuild_task_index(&mut self) {
        self.task_index.clear();
        self.task_index.reserve(self.tasks.len());
        for (index, task) in self.tasks.iter().enumerate() {
            self.task_index.insert(task.id.clone(), index);
        }
        self.task_index_version = self.tasks_version;
    }

    /// Where a row sits, read-only. The index is a mirror of the row list, so
    /// it is only trusted while it is the current revision; a miss falls back
    /// to a scan instead of rebuilding, which a lookup for a row the rail does
    /// not list would otherwise do on every event.
    fn agent_row(&self, id: &AgentId) -> Option<usize> {
        if self.agent_index_version == self.agents_version
            && let Some(index) = self.agent_index.get(id).copied()
            && self.agents.get(index).is_some_and(|agent| &agent.id == id)
        {
            return Some(index);
        }
        self.agents.iter().position(|agent| &agent.id == id)
    }

    fn task_row(&self, id: &TaskId) -> Option<usize> {
        if self.task_index_version == self.tasks_version
            && let Some(index) = self.task_index.get(id).copied()
            && self.tasks.get(index).is_some_and(|task| &task.id == id)
        {
            return Some(index);
        }
        self.tasks.iter().position(|task| &task.id == id)
    }

    /// The same lookup, allowed to refresh the mirror — the row is about to be
    /// written, which is where the index is brought back up to date.
    fn agent_position(&mut self, id: &AgentId) -> Option<usize> {
        if self.agent_index_version != self.agents_version {
            self.rebuild_agent_index();
        }
        self.agent_row(id)
    }

    fn task_position(&mut self, id: &TaskId) -> Option<usize> {
        if self.task_index_version != self.tasks_version {
            self.rebuild_task_index();
        }
        self.task_row(id)
    }

    fn agents_changed(&mut self) {
        self.agents_version = self.agents_version.wrapping_add(1);
    }

    fn tasks_changed(&mut self) {
        self.tasks_version = self.tasks_version.wrapping_add(1);
    }

    pub fn replace_tasks(&mut self, mut tasks: Vec<TaskInfo>) {
        tasks.sort_by_key(|task| task.started_at_ms);
        self.tasks = tasks;
        self.tasks_changed();
        self.rebuild_task_index();
    }

    /// `/clear`: finished tasks belonged to the cleared conversation and the
    /// daemon dropped them; running ones are processes and stay.
    pub fn drop_finished_tasks(&mut self) {
        self.tasks.retain(|task| !task.status.is_terminal());
        self.tasks_changed();
        self.rebuild_task_index();
    }

    pub fn upsert_agent(&mut self, mut info: AgentInfo) {
        // Event-owned rows must survive eviction of their old archive page.
        self.agent_pages.browsed.remove(&info.id);
        if let Some(position) = self.agent_position(&info.id) {
            if !self.agents[position].status.is_live()
                && !info.status.is_live()
                && info.finished_at_ms.is_none()
            {
                info.finished_at_ms = self.agents[position].finished_at_ms;
            }
            self.agents[position] = info;
            return;
        }
        let started_at = info.started_at_ms;
        if self
            .agents
            .last()
            .is_none_or(|agent| agent.started_at_ms <= started_at)
        {
            self.agents.push(info);
        } else {
            let index = self
                .agents
                .partition_point(|agent| agent.started_at_ms < started_at);
            self.agents.insert(index, info);
        }
        self.agents_changed();
        self.rebuild_agent_index();
    }

    pub fn upsert_cron_job(&mut self, job: pled_harness_types::CronJob) {
        match self.cron_jobs.iter_mut().find(|j| j.id == job.id) {
            Some(existing) => *existing = job,
            None => {
                self.cron_jobs.push(job);
                self.cron_jobs.sort_by_key(|j| j.created_at_ms);
            }
        }
    }

    pub fn remove_cron_job(&mut self, id: &pled_harness_types::CronJobId) {
        self.cron_jobs.retain(|j| &j.id != id);
    }

    pub fn upsert_monitor(&mut self, info: pled_harness_types::MonitorInfo) {
        match self.monitors.iter_mut().find(|m| m.id == info.id) {
            Some(existing) => *existing = info,
            None => {
                self.monitors.push(info);
                self.monitors.sort_by_key(|m| m.started_at_ms);
            }
        }
    }

    pub fn upsert_task(&mut self, info: TaskInfo) {
        if let Some(position) = self.task_position(&info.id) {
            self.tasks[position] = info;
            return;
        }
        let started_at = info.started_at_ms;
        if self
            .tasks
            .last()
            .is_none_or(|task| task.started_at_ms <= started_at)
        {
            self.tasks.push(info);
        } else {
            let index = self
                .tasks
                .partition_point(|task| task.started_at_ms < started_at);
            self.tasks.insert(index, info);
        }
        self.tasks_changed();
        self.rebuild_task_index();
    }

    pub fn agent(&self, id: &AgentId) -> Option<&AgentInfo> {
        self.agent_row(id).and_then(|index| self.agents.get(index))
    }

    pub fn agent_mut(&mut self, id: &AgentId) -> Option<&mut AgentInfo> {
        let position = self.agent_position(id)?;
        self.agents.get_mut(position)
    }

    pub fn task(&self, id: &TaskId) -> Option<&TaskInfo> {
        self.task_row(id).and_then(|index| self.tasks.get(index))
    }

    pub(crate) fn begin_agent_turn(&mut self, agent: &AgentId, turn: &TurnId) {
        let fence = self.agent_turn_fences.entry(agent.clone()).or_default();
        if fence.terminal.iter().any(|known| known == turn) {
            return;
        }
        fence.active = Some(turn.clone());
    }

    pub(crate) fn mark_agent_terminal(&mut self, agent: &AgentId, now_ms: u64) {
        if !self.agent(agent).is_some_and(|info| info.status.is_live()) {
            return;
        }
        if let Some(info) = self.agent_mut(agent) {
            info.finished_at_ms.get_or_insert(now_ms);
        }
        let fence = self.agent_turn_fences.entry(agent.clone()).or_default();
        if let Some(turn) = fence.active.take() {
            fence.terminal.push_back(turn);
            while fence.terminal.len() > 16 {
                fence.terminal.pop_front();
            }
        }
    }

    pub(crate) fn finish_agent_turn(
        &mut self,
        agent: &AgentId,
        turn: &TurnId,
        stop: &pled_harness_types::TurnStop,
        now_ms: u64,
    ) -> TurnEndMatch {
        let Some(position) = self.agent_position(agent) else {
            return TurnEndMatch::Stale;
        };
        let live = self.agents[position].status.is_live();
        let known_terminal = self
            .agent_turn_fences
            .get(agent)
            .is_some_and(|fence| fence.terminal.iter().any(|known| known == turn));
        let (has_active, active_matches) = self
            .agent_turn_fences
            .get(agent)
            .map(|fence| (fence.active.is_some(), fence.active.as_ref() == Some(turn)))
            .unwrap_or((false, false));
        let disposition = if active_matches {
            TurnEndMatch::Current
        } else if has_active {
            TurnEndMatch::Stale
        } else if known_terminal {
            TurnEndMatch::Duplicate
        } else if live {
            TurnEndMatch::Current
        } else {
            TurnEndMatch::Duplicate
        };
        if disposition == TurnEndMatch::Current {
            let fence = self.agent_turn_fences.entry(agent.clone()).or_default();
            fence.active = None;
            fence.terminal.push_back(turn.clone());
            while fence.terminal.len() > 16 {
                fence.terminal.pop_front();
            }
            if let Some(info) = self.agents.get_mut(position)
                && info.status.is_live()
            {
                info.status = match stop {
                    pled_harness_types::TurnStop::Completed => {
                        pled_harness_types::AgentStatus::Finished
                    }
                    pled_harness_types::TurnStop::Interrupted => {
                        pled_harness_types::AgentStatus::Stopped
                    }
                    pled_harness_types::TurnStop::Failed { .. } => {
                        pled_harness_types::AgentStatus::Failed
                    }
                };
                info.finished_at_ms.get_or_insert(now_ms);
            }
        }
        disposition
    }

    pub fn live_agents(&self) -> impl Iterator<Item = &AgentInfo> {
        self.agents
            .iter()
            .filter(|a| a.status.is_live() && !a.id.is_main())
    }

    /// Live non-main agents (same set `live_agents` yields): a subagent is
    /// live from spawn — `Idle` included, it sits there until `TurnStarted` —
    /// so its rail duration keeps ticking. The main agent's own liveness is
    /// gated by `turn_active` at the call sites, never by this predicate.
    pub fn has_live_agents(&self) -> bool {
        self.live_agents().next().is_some()
    }
}

#[cfg(test)]
#[path = "rail_tests.rs"]
mod rail_tests;
