use std::time::{Duration, Instant};

use pled_harness_types::{AgentId, TaskId};
use serde_json::{Value, json};

use super::poll::{
    LiveWork, MAX_POLL_REFUSALS_BEFORE_SLEEP, MAX_RUNNING_STATUS_POLLS_PER_TURN,
    MAX_SPIN_REFUSALS_BEFORE_STOP, POLL_COOLDOWN, PollCall, classify, is_sleep_poll,
    step_signature,
};
use super::*;

#[derive(Default)]
struct World {
    running_tasks: Vec<&'static str>,
    live_agents: Vec<&'static str>,
    monitors: bool,
    wake_source: bool,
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
    fn has_wake_source(&self) -> bool {
        self.wake_source
    }
}

fn busy() -> World {
    World {
        running_tasks: vec!["tsk_1", "tsk_2", "tsk_3"],
        live_agents: vec!["agt_1"],
        monitors: true,
        wake_source: true,
    }
}

fn bg(action: &str, task: Option<&str>) -> Value {
    json!({"action": action, "task_id": task})
}

fn poll(world: &World, name: &str, input: Value) -> PollCall {
    classify(name, &input, world)
}

fn admit(
    budget: &TurnBudget,
    call: PollCall,
    has_wake_source: bool,
    at: Instant,
) -> Result<bool, String> {
    budget.admit_poll(call, has_wake_source, at)
}

#[test]
fn a_running_task_is_polled_once_per_cooldown_and_the_refusal_says_to_sleep() {
    let world = busy();
    let budget = TurnBudget::default();
    let t0 = Instant::now();
    let status = || poll(&world, "bg", bg("status", Some("tsk_1")));

    assert_eq!(admit(&budget, status(), true, t0), Ok(true));
    let refused = admit(&budget, status(), true, t0 + Duration::from_secs(1)).unwrap_err();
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
    assert!(
        admit(
            &budget,
            poll(&world, "bg", bg("tail", Some("tsk_1"))),
            true,
            t0
        )
        .is_err()
    );
    // Past the cooldown the same target may be asked once more.
    let later = t0 + POLL_COOLDOWN + Duration::from_secs(1);
    assert_eq!(admit(&budget, status(), true, later), Ok(true));
}

#[test]
fn running_polls_are_capped_per_turn_whatever_the_target() {
    let world = busy();
    let budget = TurnBudget::default();
    let t0 = Instant::now();
    for (index, task) in ["tsk_1", "tsk_2", "tsk_3"].into_iter().enumerate() {
        let call = poll(&world, "bg", bg("status", Some(task)));
        let result = admit(&budget, call, true, t0);
        if (index as u32) < MAX_RUNNING_STATUS_POLLS_PER_TURN {
            assert_eq!(result, Ok(true), "{task}");
        } else {
            assert!(result.is_err(), "{task} is past the cap");
        }
    }
    // The cap holds after any cooldown.
    let later = t0 + POLL_COOLDOWN * 4;
    let call = poll(&world, "bg", bg("status", Some("tsk_1")));
    assert!(admit(&budget, call, true, later).is_err());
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
    assert_eq!(
        key(poll(
            &world,
            "bash",
            json!({"command": "ps aux | grep cargo"})
        )),
        "bash:watch"
    );
    assert_eq!(
        key(poll(&world, "bash", json!({"command": "pgrep -f cargo"}))),
        "bash:watch"
    );
    assert_eq!(
        key(poll(&world, "bash", json!({"command": "date"}))),
        "bash:watch"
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
fn a_bash_sleep_loop_is_refused_whenever_a_wake_source_is_active() {
    let subagent_only = World {
        live_agents: vec!["agt_1"],
        wake_source: true,
        ..World::default()
    };
    let monitor_only = World {
        monitors: true,
        wake_source: true,
        ..World::default()
    };
    for owner in [busy(), subagent_only, monitor_only] {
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
        // The lazy dispatcher does not hide it either.
        let lazy = json!({"name": "bash", "input": {"command": "sleep 5"}});
        assert_eq!(poll(&owner, "tool", lazy), PollCall::SleepLoop);
    }

    let alone = World::default();
    assert_eq!(
        poll(&alone, "bash", json!({"command": "sleep 60"})),
        PollCall::Other
    );
}

#[test]
fn echo_fillers_are_refused_while_waiting_and_never_reset_refusal_streak() {
    let subagent_only = World {
        live_agents: vec!["agt_1"],
        wake_source: true,
        ..World::default()
    };
    let monitor_only = World {
        monitors: true,
        wake_source: true,
        ..World::default()
    };
    for world in [busy(), subagent_only, monitor_only] {
        let budget = TurnBudget::default();
        let t0 = Instant::now();
        for cmd in ["echo waittestprov", "echo w"] {
            budget.begin_step(Some(1));
            let call = poll(&world, "bash", json!({"command": cmd}));
            assert_eq!(call, PollCall::WaitNoop, "{cmd}");
            let err = admit(&budget, call, true, t0).unwrap_err();
            assert!(err.contains("no-op commands"), "{err}");
            assert!(err.contains("end your turn now (no tool calls)"), "{err}");
        }
        assert!(budget.should_force_sleep());
    }

    // After a refused `bg status`, `echo w` extends the refusal streak instead of resetting it.
    let world = busy();
    let budget = TurnBudget::default();
    let t0 = Instant::now();
    let status = || poll(&world, "bg", bg("status", Some("tsk_1")));
    assert_eq!(admit(&budget, status(), true, t0), Ok(true));
    assert!(admit(&budget, status(), true, t0).is_err());
    assert!(!budget.should_force_sleep());
    assert!(
        admit(
            &budget,
            poll(&world, "bash", json!({"command": "echo w"})),
            true,
            t0
        )
        .is_err()
    );
    assert!(budget.should_force_sleep());
}

#[test]
fn batch_wrapping_bash_noops_sleeps_or_probes_is_classified() {
    let world = busy();
    let idle = World::default();

    let echo_batch = json!({
        "ops": [
            {"tool": "bash", "input": {"command": "echo w1"}},
            {"name": "bash", "command": "echo w2"}
        ]
    });
    assert_eq!(
        poll(&world, "batch", echo_batch.clone()),
        PollCall::WaitNoop
    );
    assert_eq!(poll(&idle, "batch", echo_batch), PollCall::IdleNoop);

    let sleep_batch = json!({
        "ops": [
            {"tool": "bash", "input": {"command": "echo w"}},
            {"tool": "bash", "input": {"command": "sleep 5"}}
        ]
    });
    assert_eq!(poll(&world, "batch", sleep_batch), PollCall::SleepLoop);

    let watch_batch = json!({
        "ops": [
            {"tool": "bash", "input": {"command": "echo checking"}},
            {"tool": "bash", "input": {"command": "pgrep cargo"}}
        ]
    });
    assert_eq!(
        poll(&world, "batch", watch_batch.clone()),
        PollCall::Running {
            key: "bash:watch".to_string(),
            target: "running work".to_string()
        }
    );
    assert_eq!(poll(&idle, "batch", watch_batch), PollCall::Other);

    let mixed_batch = json!({
        "ops": [
            {"tool": "bash", "input": {"command": "echo w"}},
            {"tool": "read", "input": {"path": "src/lib.rs"}}
        ]
    });
    assert_eq!(poll(&world, "batch", mixed_batch), PollCall::Other);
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

    assert_eq!(admit(&budget, status(), true, t0), Ok(true));
    assert!(!budget.should_force_sleep());
    assert!(admit(&budget, status(), true, t0).is_err());
    assert!(!budget.should_force_sleep(), "one refusal is not a streak");
    assert!(admit(&budget, status(), true, t0).is_err());
    assert!(budget.should_force_sleep());
    assert_eq!(MAX_POLL_REFUSALS_BEFORE_SLEEP, 2);

    // Real work in between breaks the streak.
    let budget = TurnBudget::default();
    assert_eq!(admit(&budget, status(), true, t0), Ok(true));
    assert!(admit(&budget, status(), true, t0).is_err());
    assert_eq!(admit(&budget, PollCall::Other, true, t0), Ok(false));
    assert!(admit(&budget, status(), true, t0).is_err());
    assert!(!budget.should_force_sleep());

    // Sleep loops are refusals too, with no allowance at all.
    let budget = TurnBudget::default();
    for _ in 0..MAX_POLL_REFUSALS_BEFORE_SLEEP {
        let refused = admit(&budget, PollCall::SleepLoop, true, t0).unwrap_err();
        assert!(refused.contains("Do NOT sleep or poll"), "{refused}");
    }
    assert!(budget.should_force_sleep());
}

#[test]
fn idle_echo_allows_one_step_even_parallel_then_refuses_and_stops_spin() {
    let idle = World::default();
    let budget = TurnBudget::default();
    let t0 = Instant::now();

    // Step 1: 3 parallel echo calls all succeed.
    budget.begin_step(Some(10));
    for cmd in ["echo one", "echo two", "echo three"] {
        let call = poll(&idle, "bash", json!({"command": cmd}));
        assert_eq!(call, PollCall::IdleNoop);
        assert_eq!(admit(&budget, call, false, t0), Ok(false));
    }
    assert!(!budget.should_stop_spin());

    // Steps 2..4: refused on each consecutive step; step 4 triggers spin stop.
    for step in 1..=MAX_SPIN_REFUSALS_BEFORE_STOP {
        budget.begin_step(Some(10 + step as u64));
        let call = poll(&idle, "bash", json!({"command": "echo w"}));
        let err = admit(&budget, call, false, t0).unwrap_err();
        assert!(err.contains("No-op command refused"), "{err}");
        assert_eq!(
            budget.should_stop_spin(),
            step == MAX_SPIN_REFUSALS_BEFORE_STOP
        );
    }
}

#[test]
fn repeated_identical_steps_period_1_and_2_are_caught_ignoring_intent_and_label() {
    let a1 = json!({"command": "cargo check", "intent": "first", "label": "a"});
    let a2 = json!({"command": "  cargo check  ", "intent": "second", "label": "b"});
    let sig_a = step_signature(&[("bash", &a1)]);
    assert_eq!(sig_a, step_signature(&[("bash", &a2)]));
    let b = json!({"command": "cargo test", "intent": "check"});
    let sig_b = step_signature(&[("bash", &b)]);
    assert_ne!(sig_a, sig_b);

    let t0 = Instant::now();
    // Waiting period-1: 2 allowed, 3rd & 4th refused -> force sleep.
    let budget = TurnBudget::default();
    for step in 0..2 {
        budget.begin_step(Some(sig_a));
        assert_eq!(
            admit(&budget, PollCall::Other, true, t0),
            Ok(false),
            "{step}"
        );
    }
    // A refused `echo w` must NOT break the identical-step streak.
    budget.begin_step(Some(999));
    assert!(admit(&budget, PollCall::WaitNoop, true, t0).is_err());

    budget.begin_step(Some(sig_a));
    assert!(admit(&budget, PollCall::Other, true, t0).is_err());
    assert!(budget.should_force_sleep());

    // Idle period-1: 3 allowed, next 3 refused -> stop spin.
    let budget = TurnBudget::default();
    for _ in 0..3 {
        budget.begin_step(Some(sig_a));
        assert_eq!(admit(&budget, PollCall::Other, false, t0), Ok(false));
    }
    for idx in 1..=MAX_SPIN_REFUSALS_BEFORE_STOP {
        budget.begin_step(Some(sig_a));
        assert!(admit(&budget, PollCall::Other, false, t0).is_err());
        assert_eq!(
            budget.should_stop_spin(),
            idx == MAX_SPIN_REFUSALS_BEFORE_STOP
        );
    }

    // Period-2 alternating [A, B, A, B] -> next A and B refused.
    let budget = TurnBudget::default();
    for sig in [sig_a, sig_b, sig_a, sig_b] {
        budget.begin_step(Some(sig));
        assert_eq!(admit(&budget, PollCall::Other, false, t0), Ok(false));
    }
    budget.begin_step(Some(sig_a));
    assert!(admit(&budget, PollCall::Other, false, t0).is_err());
    budget.begin_step(Some(sig_b));
    assert!(admit(&budget, PollCall::Other, false, t0).is_err());
    budget.begin_step(Some(sig_a));
    assert!(admit(&budget, PollCall::Other, false, t0).is_err());
    assert!(budget.should_stop_spin());
}

#[test]
fn a_new_turn_starts_with_a_clean_ledger() {
    let world = busy();
    let t0 = Instant::now();
    let status = || poll(&world, "bg", bg("status", Some("tsk_1")));
    let spent = TurnBudget::default();
    assert_eq!(admit(&spent, status(), true, t0), Ok(true));
    assert!(admit(&spent, status(), true, t0).is_err());
    let fresh = TurnBudget::default();
    assert_eq!(admit(&fresh, status(), true, t0), Ok(true));
    assert!(!fresh.should_force_sleep());
    assert!(!fresh.should_stop_spin());
}
