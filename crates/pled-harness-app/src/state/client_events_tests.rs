//! Seq gaps on a stream the daemon filters by `Subscribe`: holes are expected once a
//! subagent is known, and loss still arrives as an explicit marker.

use std::path::PathBuf;
use std::time::Instant;

use pled_harness_client::{ClientEvent, ClientEventContext};
use pled_harness_types::ids::{AgentId, SessionId};
use pled_harness_types::model::{Effort, ModelRoute};
use pled_harness_types::state::{AgentKind, AgentStatus, Mode};
use pled_harness_types::{AgentInfo, Config, Event, Plan, Request, SessionMeta};

use crate::state::{ClientState, Connection};

fn attached_state() -> ClientState {
    let mut state = ClientState::new(Config::default(), "1.0.0".to_string());
    state.meta = Some(SessionMeta {
        name: Some("test".into()),
        created_at_ms: 1,
        updated_at_ms: 1,
        effort: Effort::High,
        mode: Mode::Build,
        ..SessionMeta::new(
            SessionId::new("ses_test"),
            PathBuf::from("/tmp"),
            ModelRoute::new("prov", "model"),
        )
    });
    state.connection = Connection::Connected;
    state.event_connection_epoch = 1;
    state.event_session_epoch = 1;
    state.awaiting_snapshot = false;
    state
}

fn context() -> ClientEventContext {
    ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(SessionId::new("ses_test")),
    }
}

fn event(seq: u64, event: Event) -> ClientEvent {
    ClientEvent::Event {
        context: context(),
        seq,
        event,
    }
}

fn plan(seq: u64) -> ClientEvent {
    event(seq, Event::PlanUpdated(Plan::default()))
}

fn sub_agent() -> AgentInfo {
    AgentInfo {
        id: AgentId::new("sub-1"),
        name: "sub".into(),
        kind: AgentKind::Sub,
        status: AgentStatus::Thinking,
        activity: None,
        started_at_ms: 1,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("prov", "model"),
        effort: Effort::High,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    }
}

#[test]
fn a_gap_without_subagents_is_loss() {
    let mut state = attached_state();
    let now = Instant::now();
    state.apply_client_event(plan(1), now);
    state.apply_client_event(plan(3), now);
    assert!(state.resync_want);
}

#[test]
fn a_gap_after_a_subagent_appeared_is_the_interest_filter() {
    let mut state = attached_state();
    let now = Instant::now();
    state.apply_client_event(plan(1), now);
    state.apply_client_event(event(2, Event::AgentUpdated(sub_agent())), now);
    // The daemon dropped the subagent's deltas 3..=9.
    assert!(state.apply_client_event(plan(10), now));
    assert!(!state.resync_want);
    assert_eq!(state.last_event_seq, Some(10));
    // An older seq is still stale, never applied.
    assert!(!state.apply_client_event(plan(7), now));
}

#[test]
fn loss_on_a_filtered_stream_still_resyncs() {
    let mut state = attached_state();
    let now = Instant::now();
    state.apply_client_event(event(1, Event::AgentUpdated(sub_agent())), now);
    assert!(state.apply_client_event(ClientEvent::ResyncNeeded { context: context() }, now,));
    assert!(state.resync_want);
    assert_eq!(state.take_resync_request(now), Some(Request::GetSnapshot));
}

fn warn_notices(state: &ClientState) -> Vec<String> {
    state
        .transcript
        .cells
        .iter()
        .filter_map(|cell| match &cell.kind {
            crate::state::CellKind::WarnBlock(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn empty_snapshot(state: &ClientState, seq: u64) -> pled_harness_types::SessionSnapshot {
    pled_harness_types::SessionSnapshot {
        meta: state.meta.clone().expect("attached"),
        agents: Vec::new(),
        next_agent: None,
        plan: Plan::default(),
        tasks: Vec::new(),
        usage: Default::default(),
        transcript: Vec::new(),
        has_more_history: false,
        pending_permissions: Vec::new(),
        pending_questions: Vec::new(),
        turn_active: false,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        cron_jobs: Vec::new(),
        monitors: Vec::new(),
        instructions: Default::default(),
        seq,
    }
}

/// The notice rides on `Connected`, but the snapshot after it resets the
/// transcript; it must land after that reset, once.
#[test]
fn daemon_version_notice_survives_the_snapshot_that_follows_connected() {
    let mut state = attached_state();
    let change = pled_harness_client::DaemonVersionChange {
        daemon_version: "0.4.1".into(),
        daemon_protocol: 13,
        client_version: "0.5.0".into(),
        client_protocol: 14,
        outcome: pled_harness_client::DaemonOutcome::Restarted,
    };
    assert!(state.apply_client_event(
        ClientEvent::Connected {
            context: context(),
            daemon_version: "0.5.0".into(),
            pid: 7,
            version_change: Some(change),
        },
        Instant::now(),
    ));
    assert!(warn_notices(&state).is_empty(), "held until the snapshot");

    assert!(state.apply_snapshot(empty_snapshot(&state, 5), Instant::now()));
    assert_eq!(
        warn_notices(&state),
        vec![
            "daemon was running an older build · restarted it, session reattached\n\
             0.4.1 → 0.5.0 · protocol 13 → 14"
                .to_string()
        ]
    );
    assert!(state.apply_snapshot(empty_snapshot(&state, 6), Instant::now()));
    assert!(warn_notices(&state).is_empty(), "shown once, not re-pushed");
}
