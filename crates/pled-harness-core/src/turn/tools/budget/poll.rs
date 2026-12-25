//! Anti-poll guard: a model that backgrounds a task must not spend its turn
//! asking after it. The task's end (`<task_finished>`), a subagent's report
//! (`<agent_finished>`) and a monitor's firing all wake the agent, so a status
//! call on work that is still running only burns context and tool calls.
//!
//! Only calls that target *live* work count. Inspecting a finished task or
//! agent, killing, reporting progress, stopping, sending or spawning are never
//! blocked here.

use std::collections::HashMap;
use std::time::{Duration, Instant};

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

/// What a call is, for the guard.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PollCall {
    /// Anything that is not a status poll of live work.
    Other,
    /// A status call on work that is still running.
    Running {
        /// What is polled, e.g. `bg:tsk_1`, `agent:list`.
        key: String,
        /// How the refusal names it.
        target: String,
    },
    /// A `bash` sleep/wait loop while the agent owns a running background task.
    SleepLoop,
}

/// What the guard needs to know about the world: only live work is policed.
pub(super) trait LiveWork {
    fn task_running(&self, id: &TaskId) -> bool;
    fn any_task_running(&self) -> bool;
    fn agent_live(&self, id: &AgentId) -> bool;
    fn any_agent_live(&self) -> bool;
    fn monitors_live(&self) -> bool;
    /// The calling agent owns a running background task.
    fn owns_running_task(&self) -> bool;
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

    fn owns_running_task(&self) -> bool {
        self.session.has_running_tasks_for(&self.agent.id())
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
        if is_sleep_poll(command) && world.owns_running_task() {
            PollCall::SleepLoop
        } else {
            PollCall::Other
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

/// Programs a wait loop may use besides `sleep`: they only look at things.
const WATCH_PROGRAMS: &[&str] = &[
    "sleep", "ps", "pgrep", "pidof", "tail", "head", "cat", "ls", "true", "false", "echo", "wc",
    "stat", "grep", "date", "test", "[",
];
/// Shell keywords that may open a segment of a poll loop.
const LOOP_KEYWORDS: &[&str] = &["while", "until", "do", "then", "if", "elif", "else", "!"];
const LOOP_CLOSERS: &[&str] = &["done", "fi"];
const SILENT_REDIRECTS: &[&str] = &[
    "2>&1",
    "&>/dev/null",
    "&> /dev/null",
    "2>/dev/null",
    "2> /dev/null",
    ">/dev/null",
    "> /dev/null",
];

/// Whether `command` is a standalone wait: one line of `sleep N`, optionally
/// chained (`&&`, `;`, `||`, `|`) with commands that only look at things, or a
/// bare `while`/`until` loop of the same. Conservative on purpose: anything
/// else — a script, a program that happens to sleep, a redirect that writes, a
/// substitution — is not a wait, so `python -c 'time.sleep(5)'` and a
/// multi-line script are never blocked.
pub(super) fn is_sleep_poll(command: &str) -> bool {
    let command = command.trim();
    if command.is_empty() || command.contains('\n') || command.contains('`') {
        return false;
    }
    let mut cleaned = command.to_string();
    for redirect in SILENT_REDIRECTS {
        cleaned = cleaned.replace(redirect, " ");
    }
    if cleaned.contains("$(") || cleaned.contains('>') || cleaned.contains('<') {
        return false;
    }
    let mut sleeps = false;
    for segment in cleaned.split([';', '&', '|']) {
        let mut words = segment.split_whitespace().peekable();
        while words.next_if(|word| LOOP_KEYWORDS.contains(word)).is_some() {}
        let Some(program) = words.next() else {
            continue;
        };
        if LOOP_CLOSERS.contains(&program) {
            if words.next().is_some() {
                return false;
            }
            continue;
        }
        if !WATCH_PROGRAMS.contains(&program) {
            return false;
        }
        sleeps |= program == "sleep";
    }
    sleeps
}

/// The turn's poll ledger: bounded by construction (a target is recorded only
/// when a poll of it is allowed, and at most
/// [`MAX_RUNNING_STATUS_POLLS_PER_TURN`] are) and dropped with the budget.
#[derive(Default)]
pub(super) struct PollState {
    last_polled: HashMap<String, Instant>,
    running_polls: u32,
    consecutive_refusals: u32,
}

impl PollState {
    /// Decide one call. `Ok(true)` means an allowed poll of running work, which
    /// carries a reminder; `Err` is the refusal the model is shown.
    pub(super) fn admit(&mut self, call: PollCall, now: Instant) -> Result<bool, String> {
        match call {
            PollCall::Other => {
                self.consecutive_refusals = 0;
                Ok(false)
            }
            PollCall::SleepLoop => {
                self.consecutive_refusals += 1;
                Err(format!(
                    "Waiting refused: your background task is still running. Do NOT sleep or \
                     poll for it. {WAKE_HINT}"
                ))
            }
            PollCall::Running { key, target } => {
                let cooling = self
                    .last_polled
                    .get(&key)
                    .is_some_and(|at| now.saturating_duration_since(*at) < POLL_COOLDOWN);
                if cooling || self.running_polls >= MAX_RUNNING_STATUS_POLLS_PER_TURN {
                    self.consecutive_refusals += 1;
                    return Err(format!(
                        "Status polling refused: {target} is still running. Do NOT poll. \
                         {WAKE_HINT}"
                    ));
                }
                self.last_polled.insert(key, now);
                self.running_polls += 1;
                Ok(true)
            }
        }
    }

    pub(super) fn should_force_sleep(&self) -> bool {
        self.consecutive_refusals >= MAX_POLL_REFUSALS_BEFORE_SLEEP
    }
}

const WAKE_HINT: &str = "If you have no other independent work, end your turn now (no tool \
     calls) \u{2014} you wake automatically when <task_finished>/<agent_finished> arrives.";

/// Appended to an allowed status call on running work.
pub(in crate::turn::tools) const STILL_RUNNING_REMINDER: &str =
    "\n[Still running \u{2014} do not poll again; end your turn; <task_finished> wakes you.]";
