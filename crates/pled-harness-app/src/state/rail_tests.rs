use super::*;
use pled_harness_types::{AgentKind, AgentStatus, Effort, ModelRoute, TurnId, TurnStop};

fn agent(id: AgentId, status: AgentStatus) -> AgentInfo {
    let kind = if id.is_main() {
        AgentKind::Main
    } else {
        AgentKind::Sub
    };
    AgentInfo {
        id,
        name: "a".to_string(),
        kind,
        status,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("prov", "model"),
        effort: Effort::High,
        parent: (kind == AgentKind::Sub).then(AgentId::main),
        summary: None,
        error: None,
    }
}

#[test]
fn an_idle_subagent_is_still_live() {
    let mut rail = RailState::default();
    assert!(!rail.has_live_agents());

    // A subagent sits in `Idle` between spawn and `TurnStarted` — live, so the
    // rail keeps ticking its duration and the screen never reads quiet.
    rail.upsert_agent(agent(AgentId::new("sub_1"), AgentStatus::Idle));
    assert!(rail.has_live_agents());
}

#[test]
fn the_main_agents_own_row_is_not_a_live_agent() {
    // Main's activity is gated by `turn_active` at the call sites — a stale
    // `Thinking` row left after `TurnEnded` must not tick on its own.
    let mut rail = RailState::default();
    for status in [
        AgentStatus::Idle,
        AgentStatus::Thinking,
        AgentStatus::RunningTool,
        AgentStatus::WaitingApproval,
    ] {
        rail.upsert_agent(agent(AgentId::main(), status));
        assert!(!rail.has_live_agents(), "main {status:?} must not count");
    }
}

#[test]
fn a_terminal_subagent_is_not_live() {
    let mut rail = RailState::default();
    rail.upsert_agent(agent(AgentId::new("sub_1"), AgentStatus::RunningTool));
    assert!(rail.has_live_agents());

    for status in [
        AgentStatus::Finished,
        AgentStatus::Failed,
        AgentStatus::Stopped,
    ] {
        rail.upsert_agent(agent(AgentId::new("sub_1"), status));
        assert!(!rail.has_live_agents(), "{status:?} is terminal");
    }
}

#[test]
fn direct_agent_vector_edits_do_not_break_indexed_lookup() {
    let mut rail = RailState::default();
    let id = AgentId::new("sub_1");
    rail.agents
        .push(agent(id.clone(), AgentStatus::RunningTool));
    assert!(rail.agent(&id).is_some());

    rail.agents[0].id = AgentId::new("sub_2");
    assert!(rail.agent(&id).is_none());
    assert!(rail.agent(&AgentId::new("sub_2")).is_some());
}

#[test]
fn stale_agent_turn_end_cannot_finish_the_new_turn() {
    let mut rail = RailState::default();
    let id = AgentId::new("sub_1");
    let old_turn = TurnId::new("turn_old");
    let new_turn = TurnId::new("turn_new");
    rail.upsert_agent(agent(id.clone(), AgentStatus::RunningTool));
    rail.begin_agent_turn(&id, &old_turn);
    rail.begin_agent_turn(&id, &new_turn);

    assert_eq!(
        rail.finish_agent_turn(&id, &old_turn, &TurnStop::Completed, 1),
        TurnEndMatch::Stale
    );
    assert!(rail.agent(&id).is_some_and(|info| info.status.is_live()));
    assert_eq!(
        rail.finish_agent_turn(&id, &new_turn, &TurnStop::Completed, 2),
        TurnEndMatch::Current
    );
    assert_eq!(
        rail.agent(&id).map(|info| info.status),
        Some(AgentStatus::Finished)
    );
    assert_eq!(
        rail.finish_agent_turn(
            &id,
            &new_turn,
            &TurnStop::Failed {
                message: "late".into(),
            },
            3
        ),
        TurnEndMatch::Duplicate
    );
    assert_eq!(
        rail.agent(&id).map(|info| info.status),
        Some(AgentStatus::Finished)
    );
}

#[test]
fn cron_jobs_and_monitors_are_upserted_by_id() {
    use pled_harness_types::{
        CronJob, CronJobId, CronSchedule, MonitorCondition, MonitorId, MonitorInfo, MonitorStatus,
    };

    let mut rail = RailState::default();
    let job = CronJob {
        id: CronJobId::new("cron_1"),
        name: "first".to_string(),
        schedule: CronSchedule::every(60),
        prompt: "x".to_string(),
        enabled: true,
        created_at_ms: 10,
        last_run_ms: None,
        next_run_ms: Some(70),
        last_status: None,
    };
    rail.upsert_cron_job(job.clone());
    let mut renamed = job.clone();
    renamed.name = "renamed".to_string();
    rail.upsert_cron_job(renamed);
    assert_eq!(rail.cron_jobs.len(), 1);
    assert_eq!(rail.cron_jobs[0].name, "renamed");

    rail.remove_cron_job(&CronJobId::new("cron_1"));
    assert!(rail.cron_jobs.is_empty());

    let monitor = MonitorInfo {
        id: MonitorId::new("mon_1"),
        label: "build".to_string(),
        condition: MonitorCondition::FileExists {
            path: "done".to_string(),
        },
        poll_interval_secs: 5,
        started_at_ms: 0,
        status: MonitorStatus::Watching,
        last_check_ms: None,
        fired_at_ms: None,
    };
    rail.upsert_monitor(monitor.clone());

    let mut fired = monitor;
    fired.status = MonitorStatus::Fired;
    rail.upsert_monitor(fired);
    assert_eq!(rail.monitors.len(), 1);
    assert_eq!(rail.monitors[0].status, MonitorStatus::Fired);
}

#[test]
fn a_row_lookup_survives_a_list_changed_behind_the_index() {
    let mut rail = RailState::default();
    let first = AgentId::new("agt_first");
    let second = AgentId::new("agt_second");
    rail.upsert_agent(agent(first.clone(), AgentStatus::RunningTool));
    rail.upsert_agent(agent(second.clone(), AgentStatus::RunningTool));

    // A snapshot replaces the list without going through the index: the same
    // length, different rows. A lookup that trusted the old positions would
    // answer with the wrong agent.
    rail.agents = vec![
        agent(AgentId::new("agt_other"), AgentStatus::Finished),
        agent(first.clone(), AgentStatus::Finished),
    ];
    assert_eq!(
        rail.agent(&first).map(|agent| agent.id.clone()),
        Some(first)
    );
    assert!(rail.agent(&second).is_none());
    assert!(rail.agent(&AgentId::new("agt_missing")).is_none());
}

#[test]
fn a_lookup_for_a_row_the_rail_does_not_list_keeps_the_index_usable() {
    let mut rail = RailState::default();
    let known = AgentId::new("agt_known");
    rail.upsert_agent(agent(known.clone(), AgentStatus::RunningTool));
    let version = rail.agents_version;
    let index_version = rail.agent_index_version;
    assert_eq!(version, index_version);

    for _ in 0..4 {
        assert!(rail.agent(&AgentId::new("agt_gone")).is_none());
    }
    assert_eq!(
        rail.agent_index_version, index_version,
        "a miss must not invalidate the index it just proved current"
    );
    assert_eq!(
        rail.agent(&known).map(|agent| agent.id.clone()),
        Some(known)
    );
}

#[test]
fn a_newer_row_still_updates_in_place_after_an_upsert() {
    let mut rail = RailState::default();
    let id = AgentId::new("agt_first");
    rail.upsert_agent(agent(id.clone(), AgentStatus::RunningTool));
    let mut done = agent(id.clone(), AgentStatus::Finished);
    done.finished_at_ms = Some(42);
    rail.upsert_agent(done);

    assert_eq!(rail.agents.len(), 1);
    assert_eq!(
        rail.agent(&id).map(|agent| agent.status),
        Some(AgentStatus::Finished)
    );
    assert_eq!(
        rail.agent(&id).and_then(|agent| agent.finished_at_ms),
        Some(42)
    );
}
