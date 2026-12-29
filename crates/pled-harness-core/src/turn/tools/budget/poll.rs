//! Anti-poll and anti-spin guard: a model that backgrounds work must not spend
//! its turn asking after it, sleeping, or running filler no-op commands like
//! `echo w`. The task's end (`<task_finished>`), a subagent's report
//! (`<agent_finished>`) and a monitor's firing all wake the agent.
//!
//! When nothing is running to wake it, the guard still stops consecutive no-op
//! shell steps and identical repeated tool-call steps so the model cannot spin
//! forever. Only calls that target *live* work, waits, pure no-ops, or repeated
//! identical steps are policed here.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::time::{Duration, Instant};

use pled_harness_risk::{ShellIdleKind, classify_shell_idle};
use pled_harness_types::{AgentId, TaskId};
use serde_json::Value;

use crate::agent::Agent;
use crate::session::Session;

/// A running target is not worth asking after again within this window.
pub(super) const POLL_COOLDOWN: Duration = Duration::from_secs(30);
/// Status calls on running work one turn may make in total.
pub(super) const MAX_RUNNING_STATUS_POLLS_PER_TURN: u32 = 2;
/// Refusals in a row after which the turn is ended for the agent: it is asleep
/// and the end of its work wakes it.
pub(super) const MAX_POLL_REFUSALS_BEFORE_SLEEP: u32 = 2;
/// Idle no-op / repeated-call refusals in a row before stopping a spinning turn.
pub(super) const MAX_SPIN_REFUSALS_BEFORE_STOP: u32 = 3;
/// Consecutive idle no-op steps tolerated before refusing them.
pub(super) const MAX_IDLE_NOOP_STEPS: u32 = 1;
/// Identical steps allowed in a row before refusing while waiting on live work.
pub(super) const MAX_IDENTICAL_STEPS_WHILE_WAITING: usize = 2;
/// Identical steps allowed in a row before refusing while idle.
pub(super) const MAX_IDENTICAL_STEPS_IDLE: usize = 3;
/// Maximum recent step signatures kept for period-1 / period-2 loop detection.
const MAX_RECENT_STEPS: usize = 8;

/// What a call is, for the guard.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PollCall {
    /// Anything that is not a status poll, sleep wait, or pure no-op.
    Other,
    /// A status call on work that is still running.
    Running {
        /// What is polled, e.g. `bg:tsk_1`, `agent:list`, `bash:watch`.
        key: String,
        /// How the refusal names it.
        target: String,
    },
    /// A `bash` sleep/wait loop while background work can wake the agent.
    SleepLoop,
    /// A pure no-op shell command (like `echo w` / `true`) while waiting.
    WaitNoop,
    /// A pure no-op shell command when no wake source is active.
    IdleNoop,
}

/// What the guard needs to know about the world: only live work is policed as waiting.
pub(super) trait LiveWork {
    fn task_running(&self, id: &TaskId) -> bool;
    fn any_task_running(&self) -> bool;
    fn agent_live(&self, id: &AgentId) -> bool;
    fn any_agent_live(&self) -> bool;
    fn monitors_live(&self) -> bool;
    /// Something running will wake the calling agent (owned task, or main's subagent/monitor).
    fn has_wake_source(&self) -> bool;
}

/// [`LiveWork`] read from the session on behalf of one agent.
pub(super) struct SessionWork<'a> {
    pub(super) session: &'a Session,
    pub(super) agent: &'a Agent,
}

impl LiveWork for SessionWork<'_> {
    fn task_running(&self, id: &TaskId) -> bool {
        self.session
            .tasks
            .info(id)
            .is_some_and(|task| !task.status.is_terminal())
    }

    fn any_task_running(&self) -> bool {
        self.session
            .tasks_of_session()
            .iter()
            .any(|task| !task.status.is_terminal())
    }

    fn agent_live(&self, id: &AgentId) -> bool {
        *id != self.agent.id()
            && !id.is_main()
            && self
                .session
                .agent(id)
                .is_some_and(|agent| agent.status().is_live())
    }

    fn any_agent_live(&self) -> bool {
        let own = self.agent.id();
        self.session
            .agent_infos()
            .iter()
            .any(|info| info.id != own && !info.id.is_main() && info.status.is_live())
    }

    fn monitors_live(&self) -> bool {
        self.session.scheduler.live_monitor_count() > 0
    }

    fn has_wake_source(&self) -> bool {
        self.session.has_wake_source_for(self.agent)
    }
}

/// Classify one call. A call through the lazy-tool dispatcher is judged as the
/// call it carries.
pub(super) fn classify(name: &str, input: &Value, world: &dyn LiveWork) -> PollCall {
    let (name, input) = crate::compaction::history_call(name, input);
    let action = input.get("action").and_then(Value::as_str).unwrap_or("");
    if name == pled_harness_tools::builtin::bg::NAME {
        classify_bg(action, &input, world)
    } else if name == pled_harness_tools::builtin::agent::NAME {
        classify_agent(action, &input, world)
    } else if name == pled_harness_tools::builtin::schedule::MONITOR_NAME {
        if action == "list" && world.monitors_live() {
            PollCall::Running {
                key: "monitor:list".to_string(),
                target: "a monitor".to_string(),
            }
        } else {
            PollCall::Other
        }
    } else if name == pled_harness_tools::builtin::bash::NAME {
        let command = input.get("command").and_then(Value::as_str).unwrap_or("");
        classify_bash(command, world.has_wake_source())
    } else if name == pled_harness_tools::builtin::batch::NAME {
        classify_batch(&input, world.has_wake_source())
    } else {
        PollCall::Other
    }
}

fn classify_bash(command: &str, has_wake_source: bool) -> PollCall {
    match classify_shell_idle(command) {
        ShellIdleKind::SleepWait => {
            if has_wake_source {
                PollCall::SleepLoop
            } else {
                PollCall::Other
            }
        }
        ShellIdleKind::Noop => {
            if has_wake_source {
                PollCall::WaitNoop
            } else {
                PollCall::IdleNoop
            }
        }
        ShellIdleKind::StatusWatch => {
            if has_wake_source {
                PollCall::Running {
                    key: "bash:watch".to_string(),
                    target: "running work".to_string(),
                }
            } else {
                PollCall::Other
            }
        }
        ShellIdleKind::Work => PollCall::Other,
    }
}

fn classify_batch(input: &Value, has_wake_source: bool) -> PollCall {
    let Some(ops) = input.get("ops").and_then(Value::as_array) else {
        return PollCall::Other;
    };
    if ops.is_empty() {
        return PollCall::Other;
    }
    let mut all_bash_noop = true;
    let mut all_bash_noop_or_watch = true;
    let mut has_watch = false;
    for raw in ops {
        let Some(map) = raw.as_object() else {
            return PollCall::Other;
        };
        let tool = ["tool", "name"]
            .iter()
            .filter_map(|key| map.get(*key).and_then(Value::as_str))
            .map(str::trim)
            .find(|s| !s.is_empty());
        if tool != Some(pled_harness_tools::builtin::bash::NAME) {
            return PollCall::Other;
        }
        let command = ["input", "parameters", "args", "arguments"]
            .iter()
            .find_map(|key| map.get(*key).and_then(Value::as_object))
            .and_then(|obj| obj.get("command").and_then(Value::as_str))
            .or_else(|| map.get("command").and_then(Value::as_str))
            .unwrap_or("");
        match classify_shell_idle(command) {
            ShellIdleKind::SleepWait if has_wake_source => return PollCall::SleepLoop,
            ShellIdleKind::Noop => {}
            ShellIdleKind::StatusWatch => {
                all_bash_noop = false;
                has_watch = true;
            }
            ShellIdleKind::SleepWait | ShellIdleKind::Work => {
                all_bash_noop = false;
                all_bash_noop_or_watch = false;
            }
        }
    }
    if all_bash_noop {
        if has_wake_source {
            PollCall::WaitNoop
        } else {
            PollCall::IdleNoop
        }
    } else if has_wake_source && all_bash_noop_or_watch && has_watch {
        PollCall::Running {
            key: "bash:watch".to_string(),
            target: "running work".to_string(),
        }
    } else {
        PollCall::Other
    }
}

fn classify_bg(action: &str, input: &Value, world: &dyn LiveWork) -> PollCall {
    match action {
        "status" | "tail" => {
            let Some(id) = input.get("task_id").and_then(Value::as_str) else {
                return PollCall::Other;
            };
            if world.task_running(&TaskId::new(id)) {
                PollCall::Running {
                    key: format!("bg:{id}"),
                    target: format!("background task {id}"),
                }
            } else {
                PollCall::Other
            }
        }
        "list" if world.any_task_running() => PollCall::Running {
            key: "bg:list".to_string(),
            target: "a background task".to_string(),
        },
        _ => PollCall::Other,
    }
}

fn classify_agent(action: &str, input: &Value, world: &dyn LiveWork) -> PollCall {
    match action {
        "ask_status" | "result" => {
            let Some(id) = input.get("agent_id").and_then(Value::as_str) else {
                return PollCall::Other;
            };
            if world.agent_live(&AgentId::new(id)) {
                PollCall::Running {
                    key: format!("agent:{id}"),
                    target: format!("agent {id}"),
                }
            } else {
                PollCall::Other
            }
        }
        "list" if world.any_agent_live() => PollCall::Running {
            key: "agent:list".to_string(),
            target: "a subagent".to_string(),
        },
        _ => PollCall::Other,
    }
}

/// Whether `command` is a standalone sleep/wait command.
#[cfg(test)]
pub(super) fn is_sleep_poll(command: &str) -> bool {
    classify_shell_idle(command) == ShellIdleKind::SleepWait
}

struct HashWriter<'a>(&'a mut DefaultHasher);

impl Write for HashWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn hash_canonical_value(hasher: &mut DefaultHasher, value: &Value, is_bash_top: bool) {
    match value {
        Value::Null => hasher.write_u8(0),
        Value::Bool(b) => {
            hasher.write_u8(1);
            hasher.write_u8(u8::from(*b));
        }
        Value::Number(n) => {
            hasher.write_u8(2);
            let _ = write!(HashWriter(hasher), "{n}");
        }
        Value::String(s) => {
            hasher.write_u8(3);
            s.len().hash(hasher);
            hasher.write(s.as_bytes());
        }
        Value::Array(items) => {
            hasher.write_u8(4);
            items.len().hash(hasher);
            for item in items {
                hash_canonical_value(hasher, item, false);
            }
        }
        Value::Object(map) => {
            hasher.write_u8(5);
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                if is_bash_top && matches!(k.as_str(), "intent" | "label") {
                    continue;
                }
                if !is_bash_top && k == "intent" {
                    continue;
                }
                sorted.insert(k.as_str(), v);
            }
            sorted.len().hash(hasher);
            for (k, v) in sorted {
                k.len().hash(hasher);
                hasher.write(k.as_bytes());
                if is_bash_top
                    && k == "command"
                    && let Some(cmd) = v.as_str()
                {
                    let trimmed = cmd.trim();
                    hasher.write_u8(3);
                    trimmed.len().hash(hasher);
                    hasher.write(trimmed.as_bytes());
                } else {
                    hash_canonical_value(hasher, v, false);
                }
            }
        }
    }
}

/// Canonical hash of one model step's tool calls, ignoring `"intent"` (and
/// `"label"` for `bash`) and trimming `bash` commands so cosmetic rewrites do
/// not disguise identical repeated steps.
pub(in crate::turn::tools) fn step_signature(calls: &[(&str, &Value)]) -> u64 {
    let mut hasher = DefaultHasher::new();
    calls.len().hash(&mut hasher);
    for (raw_name, raw_input) in calls {
        let (name, input) = crate::compaction::history_call(raw_name, raw_input);
        name.len().hash(&mut hasher);
        hasher.write(name.as_bytes());
        let is_bash = name == pled_harness_tools::builtin::bash::NAME;
        hash_canonical_value(&mut hasher, &input, is_bash);
    }
    hasher.finish()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum StepRepeatState {
    #[default]
    Undecided,
    Allowed,
    RefusedWaiting,
    RefusedIdle,
}

fn is_repeated_step(recent: &VecDeque<u64>, sig: u64, has_wake_source: bool) -> bool {
    let threshold = if has_wake_source {
        MAX_IDENTICAL_STEPS_WHILE_WAITING
    } else {
        MAX_IDENTICAL_STEPS_IDLE
    };
    let trailing = recent.iter().rev().take_while(|&&prev| prev == sig).count();
    if trailing >= threshold {
        return true;
    }
    let len = recent.len();
    if len >= 4 {
        let (a, b, c, d) = (
            recent[len - 4],
            recent[len - 3],
            recent[len - 2],
            recent[len - 1],
        );
        if a == c && b == d && a != b && (sig == a || sig == b) {
            return true;
        }
    }
    false
}

/// The turn's poll and spin ledger: bounded by construction (`last_polled` by
/// [`MAX_RUNNING_STATUS_POLLS_PER_TURN`], `recent_steps` by [`MAX_RECENT_STEPS`])
/// and dropped with the budget.
#[derive(Default)]
pub(super) struct PollState {
    last_polled: HashMap<String, Instant>,
    running_polls: u32,
    consecutive_poll_refusals: u32,
    consecutive_spin_refusals: u32,
    step: u64,
    idle_noop_steps: u32,
    last_idle_noop_step: Option<u64>,
    current_step_sig: Option<u64>,
    step_repeat_state: StepRepeatState,
    recent_steps: VecDeque<u64>,
}

impl PollState {
    /// Start a new model step's tool dispatch batch.
    pub(super) fn begin_step(&mut self, step_sig: Option<u64>) {
        self.step = self.step.saturating_add(1);
        self.current_step_sig = step_sig;
        self.step_repeat_state = StepRepeatState::Undecided;
    }

    fn reset_streaks(&mut self) {
        self.consecutive_poll_refusals = 0;
        self.consecutive_spin_refusals = 0;
        self.idle_noop_steps = 0;
        self.last_idle_noop_step = None;
    }

    fn record_step(&mut self, sig: u64) {
        if self.recent_steps.len() >= MAX_RECENT_STEPS {
            self.recent_steps.pop_front();
        }
        self.recent_steps.push_back(sig);
    }

    /// Decide one call. `Ok(true)` means an allowed poll of running work, which
    /// carries a reminder; `Err` is the refusal the model is shown.
    pub(super) fn admit(
        &mut self,
        call: PollCall,
        has_wake_source: bool,
        now: Instant,
    ) -> Result<bool, String> {
        match call {
            PollCall::SleepLoop => {
                self.consecutive_poll_refusals += 1;
                Err(format!(
                    "Waiting refused: background work is still running. Do NOT sleep or poll for \
                     it. {WAKE_HINT}"
                ))
            }
            PollCall::WaitNoop => {
                self.consecutive_poll_refusals += 1;
                Err(format!(
                    "Waiting refused: background work is still running. Do NOT run no-op \
                     commands (like echo/true) to wait or pass time. {WAKE_HINT}"
                ))
            }
            PollCall::Running { key, target } => {
                let cooling = self
                    .last_polled
                    .get(&key)
                    .is_some_and(|at| now.saturating_duration_since(*at) < POLL_COOLDOWN);
                if cooling || self.running_polls >= MAX_RUNNING_STATUS_POLLS_PER_TURN {
                    self.consecutive_poll_refusals += 1;
                    return Err(format!(
                        "Status polling refused: {target} is still running. Do NOT poll. \
                         {WAKE_HINT}"
                    ));
                }
                self.last_polled.insert(key, now);
                self.running_polls += 1;
                Ok(true)
            }
            PollCall::IdleNoop => {
                let new_step = self.step == 0 || self.last_idle_noop_step != Some(self.step);
                if new_step {
                    self.idle_noop_steps += 1;
                    if self.step > 0 {
                        self.last_idle_noop_step = Some(self.step);
                    }
                }
                if self.idle_noop_steps > MAX_IDLE_NOOP_STEPS {
                    if new_step {
                        self.consecutive_spin_refusals += 1;
                    }
                    return Err(IDLE_NOOP_REFUSAL.to_string());
                }
                Ok(false)
            }
            PollCall::Other => {
                let Some(sig) = self.current_step_sig else {
                    self.reset_streaks();
                    return Ok(false);
                };
                match self.step_repeat_state {
                    StepRepeatState::Undecided => {
                        if is_repeated_step(&self.recent_steps, sig, has_wake_source) {
                            if has_wake_source {
                                self.step_repeat_state = StepRepeatState::RefusedWaiting;
                                self.consecutive_poll_refusals += 1;
                                Err(format!(
                                    "Repeated call refused: you ran this exact same call \
                                     repeatedly while background work is still running. Do NOT \
                                     poll or stall. {WAKE_HINT}"
                                ))
                            } else {
                                self.step_repeat_state = StepRepeatState::RefusedIdle;
                                self.consecutive_spin_refusals += 1;
                                Err(IDLE_REPEAT_REFUSAL.to_string())
                            }
                        } else {
                            self.step_repeat_state = StepRepeatState::Allowed;
                            self.record_step(sig);
                            self.reset_streaks();
                            Ok(false)
                        }
                    }
                    StepRepeatState::Allowed => {
                        self.reset_streaks();
                        Ok(false)
                    }
                    StepRepeatState::RefusedWaiting => Err(format!(
                        "Repeated call refused: you ran this exact same call repeatedly while \
                         background work is still running. Do NOT poll or stall. {WAKE_HINT}"
                    )),
                    StepRepeatState::RefusedIdle => Err(IDLE_REPEAT_REFUSAL.to_string()),
                }
            }
        }
    }

    pub(super) fn should_force_sleep(&self) -> bool {
        self.consecutive_poll_refusals >= MAX_POLL_REFUSALS_BEFORE_SLEEP
    }

    pub(super) fn should_stop_spin(&self) -> bool {
        self.consecutive_spin_refusals >= MAX_SPIN_REFUSALS_BEFORE_STOP
    }
}

const WAKE_HINT: &str = "If you have no other independent work, end your turn now (no tool \
     calls) \u{2014} you wake automatically when <task_finished>/<agent_finished> arrives.";

const IDLE_NOOP_REFUSAL: &str = "No-op command refused: this command changes nothing and inspects \
     nothing. Perform real work with your tools, or end your turn and reply to the user.";

const IDLE_REPEAT_REFUSAL: &str = "Repeated call refused: you already ran this exact same call \
     multiple times in a row. Change your arguments, try a different approach, or end your turn.";

/// Appended to an allowed status call on running work.
pub(in crate::turn::tools) const STILL_RUNNING_REMINDER: &str = "\n[Still running \u{2014} do not \
     poll again; end your turn (no tool calls); <task_finished>/<agent_finished> wakes you.]";
