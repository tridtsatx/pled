use std::path::PathBuf;

use pled_harness_client::{ClientError, ClientEventContext};
use pled_harness_types::{
    AgentId, AutoEffortMode, Config, Effort, Mode, ModelRoute, Reply, SessionId, SessionMeta,
    TranscriptItem, TranscriptKind,
};

use super::{begin_panel_load, fold_load_older_agent_history_reply, fold_load_panel_reply};
use crate::state::{ClientState, PanelTarget};

fn make_state(agent: &AgentId) -> (ClientState, ClientEventContext) {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    let session = SessionId::new("ses_1");
    state.session.meta = Some(SessionMeta {
        id: session.clone(),
        name: None,
        cwd: PathBuf::from("/work"),
        git_branch: None,
        git_dirty: None,
        created_at_ms: 1,
        updated_at_ms: 1,
        model: ModelRoute::new("mock", "m"),
        effort: Effort::Medium,
        auto_effort: AutoEffortMode::default(),
        mode: Mode::Build,
        first_prompt: None,
        zdr: false,
        pinned: false,
        fusion: None,
        attached: Vec::new(),
        parent_session: None,
        branched_from_seq: None,
    });
    state.event_connection_epoch = 1;
    state.event_session_epoch = 1;
    state.awaiting_snapshot = false;
    state.panel.target = Some(PanelTarget::Agent(agent.clone()));
    let client_context = ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(session),
    };
    (state, client_context)
}

fn item(agent: &AgentId, seq: u64, text: &str) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: agent.clone(),
        ts_ms: seq * 10,
        kind: TranscriptKind::Assistant {
            text: text.to_owned(),
            complete: true,
        },
    }
}

#[test]
fn load_older_agent_history_merges_without_duplicates_and_preserves_has_more() {
    let agent = AgentId::new("sub_1");
    let (mut state, client_context) = make_state(&agent);
    let context = state.session_context();
    let target = PanelTarget::Agent(agent.clone());
    let token = begin_panel_load(&context, &target).expect("token");

    fold_load_panel_reply(
        &mut state,
        context.clone(),
        client_context.clone(),
        target,
        token,
        Ok(Reply::History {
            agent: agent.clone(),
            items: vec![item(&agent, 20, "twenty"), item(&agent, 30, "thirty")],
            has_more: true,
        }),
    );

    let tr = state
        .panel
        .owned_agent_transcript(&agent)
        .expect("owner must be recorded on initial panel load");
    assert_eq!(tr.oldest_seq(), Some(20));
    assert!(tr.has_more_history);

    state.panel.agent_transcript_for(&agent).loading_history = true;
    fold_load_older_agent_history_reply(
        &mut state,
        context.clone(),
        client_context.clone(),
        agent.clone(),
        Some(20),
        Ok(Reply::History {
            agent: agent.clone(),
            items: vec![
                item(&agent, 10, "ten"),
                item(&agent, 20, "duplicate twenty"),
            ],
            has_more: true,
        }),
    );

    let tr = state.panel.owned_agent_transcript(&agent).expect("owned");
    let seqs: Vec<u64> = tr.cells.iter().map(|c| c.id).collect();
    assert_eq!(seqs, vec![10, 20, 30]);
    assert!(tr.has_more_history);
    assert!(!tr.loading_history);

    // Final page clears has_more.
    state.panel.agent_transcript_for(&agent).loading_history = true;
    fold_load_older_agent_history_reply(
        &mut state,
        context,
        client_context,
        agent.clone(),
        Some(10),
        Ok(Reply::History {
            agent: agent.clone(),
            items: vec![item(&agent, 5, "five")],
            has_more: false,
        }),
    );

    let tr = state.panel.owned_agent_transcript(&agent).expect("owned");
    let seqs: Vec<u64> = tr.cells.iter().map(|c| c.id).collect();
    assert_eq!(seqs, vec![5, 10, 20, 30]);
    assert!(!tr.has_more_history);
    assert!(!tr.loading_history);
}

#[test]
fn load_older_agent_history_drops_mismatched_agent_and_clears_loading_on_error() {
    let agent = AgentId::new("sub_a");
    let other = AgentId::new("sub_b");
    let (mut state, client_context) = make_state(&agent);
    let context = state.session_context();
    state
        .panel
        .agent_transcript_for(&agent)
        .reset(vec![item(&agent, 20, "twenty")], true);
    state.panel.agent_transcript_for(&agent).loading_history = true;

    // Reply for a different agent is ignored.
    fold_load_older_agent_history_reply(
        &mut state,
        context.clone(),
        client_context.clone(),
        other,
        Some(20),
        Ok(Reply::History {
            agent: agent.clone(),
            items: vec![item(&agent, 1, "wrong")],
            has_more: false,
        }),
    );
    let tr = state.panel.owned_agent_transcript(&agent).expect("owned");
    assert_eq!(tr.cells.len(), 1);
    assert!(tr.loading_history);

    // Stale before_seq resets loading_history without modifying cells.
    fold_load_older_agent_history_reply(
        &mut state,
        context.clone(),
        client_context.clone(),
        agent.clone(),
        Some(99),
        Ok(Reply::History {
            agent: agent.clone(),
            items: vec![item(&agent, 1, "stale")],
            has_more: false,
        }),
    );
    let tr = state.panel.owned_agent_transcript(&agent).expect("owned");
    assert_eq!(tr.cells.len(), 1);
    assert!(!tr.loading_history);

    // Error clears loading_history and records a toast.
    state.panel.agent_transcript_for(&agent).loading_history = true;
    fold_load_older_agent_history_reply(
        &mut state,
        context,
        client_context,
        agent.clone(),
        Some(20),
        Err(ClientError::Daemon("boom".into())),
    );
    let tr = state.panel.owned_agent_transcript(&agent).expect("owned");
    assert!(!tr.loading_history);
    assert!(tr.has_more_history);
    assert!(!state.toasts.is_empty());
}
