use std::time::{Duration, Instant};

use pled_harness_types::{AgentId, TaskId};
use serde_json::{Value, json};

use super::poll::{
    LiveWork, MAX_POLL_REFUSALS_BEFORE_SLEEP, MAX_RUNNING_STATUS_POLLS_PER_TURN, POLL_COOLDOWN,
    PollCall, classify, is_sleep_poll,
};
use super::*;

#[derive(Default)]
struct World {
    running_tasks: Vec<&'static str>,
    live_agents: Vec<&'static str>,
    monitors: bool,
    owns_task: bool,
}

impl LiveWork for World {
    fn task_running(&self, id: &TaskId) -> bool {
        self.running_tasks.contains(&id.as_str())
    }
    fn any_task_running(&self) -> bool {
        !self.running_tasks.is_empty()
    }
    fn agent_live(&self, id: &AgentId) -> bool {
        self.live_agents.contains(&id.as_str())
    }
    fn any_agent_live(&self) -> bool {
        !self.live_agents.is_empty()
    }
    fn monitors_live(&self) -> bool {
        self.monitors
    }
    fn owns_running_task(&self) -> bool {
        self.owns_task
    }
}

fn busy() -> World {
    World {
        running_tasks: vec!["tsk_1", "tsk_2", "tsk_3"],
        live_agents: vec!["agt_1"],
        monitors: true,
        owns_task: true,
    }
}

fn bg(action: &str, task: Option<&str>) -> Value {
    json!({"action": action, "task_id": task})
}

fn poll(world: &World, name: &str, input: Value) -> PollCall {
    classify(name, &input, world)
}

fn admit(budget: &TurnBudget, call: PollCall, at: Instant) -> Result<bool, String> {
    budget.admit_poll(call, at)
}

#[test]
fn a_running_task_is_polled_once_per_cooldown_and_the_refusal_says_to_sleep() {
    let world = busy();
    let budget = TurnBudget::default();
    let t0 = Instant::now();
    let status = || poll(&world, "bg", bg("status", Some("tsk_1")));

    assert_eq!(admit(&budget, status(), t0), Ok(true));
    let refused = admit(&budget, status(), t0 + Duration::from_secs(1)).unwrap_err();
    assert!(
        refused.starts_with("Status polling refused: background task tsk_1 is still running."),
        "{refused}"
    );
    assert!(refused.contains("Do NOT poll."), "{refused}");
    assert!(
        refused.contains("end your turn now (no tool calls)"),
        "{refused}"
    );
    assert!(
        refused.contains("<task_finished>/<agent_finished>"),
        "{refused}"
    );
    // `tail` of the same task is the same target.
    assert!(admit(&budget, poll(&world, "bg", bg("tail", Some("tsk_1"))), t0).is_err());
    // Past the cooldown the same target may be asked once more.
    let later = t0 + POLL_COOLDOWN + Duration::from_secs(1);
    assert_eq!(admit(&budget, status(), later), Ok(true));
}

#[test]
fn running_polls_are_capped_per_turn_whatever_the_target() {
    let world = busy();
    let budget = TurnBudget::default();
    let t0 = Instant::now();
    for (index, task) in ["tsk_1", "tsk_2", "tsk_3"].into_iter().enumerate() {
        let call = poll(&world, "bg", bg("status", Some(task)));
        let result = admit(&budget, call, t0);
        if (index as u32) < MAX_RUNNING_STATUS_POLLS_PER_TURN {
            assert_eq!(result, Ok(true), "{task}");
        } else {
            assert!(result.is_err(), "{task} is past the cap");
        }
    }
    // The cap holds after any cooldown.
    let later = t0 + POLL_COOLDOWN * 4;
    let call = poll(&world, "bg", bg("status", Some("tsk_1")));
    assert!(admit(&budget, call, later).is_err());
}

#[test]
fn polls_of_each_kind_of_live_work_are_recognised() {
    let world = busy();
    let key = |call: PollCall| match call {
        PollCall::Running { key, .. } => key,
        other => panic!("not a running poll: {other:?}"),
    };
    assert_eq!(key(poll(&world, "bg", bg("list", None))), "bg:list");
    assert_eq!(
        key(poll(&world, "agent", json!({"action": "list"}))),
        "agent:list"
    );
    for action in ["ask_status", "result"] {
        let input = json!({"action": action, "agent_id": "agt_1"});
        assert_eq!(key(poll(&world, "agent", input)), "agent:agt_1");
    }
    assert_eq!(
        key(poll(&world, "monitor", json!({"action": "list"}))),
        "monitor:list"
    );
    // Through the lazy dispatcher it is the same call.
    let lazy = json!({"name": "bg", "input": {"action": "status", "task_id": "tsk_2"}});
    assert_eq!(key(poll(&world, "tool", lazy)), "bg:tsk_2");
}

#[test]
fn inspecting_finished_work_is_never_a_poll() {
    let idle = World::default();
    for (name, input) in [
        ("bg", bg("status", Some("tsk_done"))),
        ("bg", bg("tail", Some("tsk_done"))),
        ("bg", bg("list", None)),
        ("agent", json!({"action": "list"})),
        ("agent", json!({"action": "result", "agent_id": "agt_done"})),
        (
            "agent",
            json!({"action": "ask_status", "agent_id": "agt_done"}),
        ),
        ("monitor", json!({"action": "list"})),
    ] {
        assert_eq!(poll(&idle, name, input), PollCall::Other, "{name}");
    }
    // A running task does not make another, finished one a poll target.
    let world = busy();
    assert_eq!(
        poll(&world, "bg", bg("status", Some("tsk_done"))),
        PollCall::Other
    );
    // Nor a missing id: the tool answers that itself.
    assert_eq!(poll(&world, "bg", bg("status", None)), PollCall::Other);
}

#[test]
fn acting_on_running_work_is_never_a_poll() {
    let world = busy();
    for (name, input) in [
        ("bg", bg("kill", Some("tsk_1"))),
        (
            "bg",
            json!({"action": "progress", "task_id": "tsk_1", "percent": 50}),
        ),
        ("agent", json!({"action": "stop", "agent_id": "agt_1"})),
        (
            "agent",
            json!({"action": "send", "agent_id": "agt_1", "text": "hi"}),
        ),
        ("agent", json!({"action": "spawn", "prompt": "do it"})),
        ("monitor", json!({"action": "stop", "monitor_id": "mon_1"})),
        ("read", json!({"path": "src/lib.rs"})),
    ] {
        assert_eq!(poll(&world, name, input), PollCall::Other, "{name}");
    }
}

#[test]
fn a_bash_sleep_loop_is_refused_only_while_the_agent_owns_a_running_task() {
    let owner = busy();
    let sleeper = |command: &str| poll(&owner, "bash", json!({"command": command}));
    assert_eq!(sleeper("sleep 60"), PollCall::SleepLoop);
    assert_eq!(
        sleeper("sleep 30 && tail -5 build.log"),
        PollCall::SleepLoop
    );
    assert_eq!(
        sleeper("sleep 20; ps aux | grep cargo | wc -l"),
        PollCall::SleepLoop
    );
    assert_eq!(
        sleeper("while pgrep -f cargo >/dev/null 2>&1; do sleep 5; done; echo ok"),
        PollCall::SleepLoop
    );

    let alone = World::default();
    assert_eq!(
        poll(&alone, "bash", json!({"command": "sleep 60"})),
        PollCall::Other
    );
    // The lazy dispatcher does not hide it either.
    let lazy = json!({"name": "bash", "input": {"command": "sleep 5"}});
    assert_eq!(poll(&owner, "tool", lazy), PollCall::SleepLoop);
}

#[test]
fn sleep_inside_a_real_command_is_not_a_wait() {
    for command in [
        "python3 -c 'import time; time.sleep(30)'",
        "node -e 'setTimeout(()=>{}, 1000)' && sleep 1",
        "cargo test -- --test-threads=1 && sleep 1",
        "sleep 5 && cargo build",
        "sleep 5\ncargo build",
        "#!/bin/bash\nsleep 5\ntail -f log",
        "sleep 3 > out.txt",
        "sleep 1 && echo $(whoami)",
        "for i in 1 2 3; do curl -s localhost; sleep 1; done",
        "grep -rn sleep src/",
        "cat sleep.txt",
        "",
    ] {
        assert!(!is_sleep_poll(command), "{command:?}");
    }
    assert!(is_sleep_poll("sleep 2"));
    assert!(is_sleep_poll("sleep 10 || true"));
}

#[test]
fn consecutive_refusals_force_sleep_and_any_other_call_resets_them() {
    let world = busy();
    let budget = TurnBudget::default();
    let t0 = Instant::now();
    let status = || poll(&world, "bg", bg("status", Some("tsk_1")));

    assert_eq!(admit(&budget, status(), t0), Ok(true));
    assert!(!budget.should_force_sleep());
    assert!(admit(&budget, status(), t0).is_err());
    assert!(!budget.should_force_sleep(), "one refusal is not a streak");
    assert!(admit(&budget, status(), t0).is_err());
    assert!(budget.should_force_sleep());
    assert_eq!(MAX_POLL_REFUSALS_BEFORE_SLEEP, 2);

    // Real work in between breaks the streak.
    let budget = TurnBudget::default();
    assert_eq!(admit(&budget, status(), t0), Ok(true));
    assert!(admit(&budget, status(), t0).is_err());
    assert_eq!(admit(&budget, PollCall::Other, t0), Ok(false));
    assert!(admit(&budget, status(), t0).is_err());
    assert!(!budget.should_force_sleep());

    // Sleep loops are refusals too, with no allowance at all.
    let budget = TurnBudget::default();
    for _ in 0..MAX_POLL_REFUSALS_BEFORE_SLEEP {
        let refused = admit(&budget, PollCall::SleepLoop, t0).unwrap_err();
        assert!(refused.contains("Do NOT sleep or poll"), "{refused}");
    }
    assert!(budget.should_force_sleep());
}

#[test]
fn a_new_turn_starts_with_a_clean_ledger() {
    let world = busy();
    let t0 = Instant::now();
    let status = || poll(&world, "bg", bg("status", Some("tsk_1")));
    let spent = TurnBudget::default();
    assert_eq!(admit(&spent, status(), t0), Ok(true));
    assert!(admit(&spent, status(), t0).is_err());
    let fresh = TurnBudget::default();
    assert_eq!(admit(&fresh, status(), t0), Ok(true));
    assert!(!fresh.should_force_sleep());
}
