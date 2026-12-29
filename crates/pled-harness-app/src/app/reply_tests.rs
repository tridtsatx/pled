use std::path::PathBuf;

use pled_harness_client::{ClientError, ClientEventContext};
use pled_harness_types::{
    Attach, Config, Effort, Mode, ModelRoute, Plan, Reply, SessionId, SessionMeta, SessionSnapshot,
    UsageTotals,
};

use super::super::OrchestrationHooks;
use super::super::attach::fold_attach_finished;
use super::handle_reply;
use crate::action::Action;
use crate::state::ClientState;

#[derive(Default)]
struct RecordingHooks {
    sessions_changed: bool,
    prompt_insertions: Vec<String>,
}

impl crate::state::EventHooks for RecordingHooks {}

impl OrchestrationHooks for RecordingHooks {
    type FrontendBg = ();

    fn on_prompt_inserted(&mut self, text: String) {
        self.prompt_insertions.push(text);
    }

    fn on_sessions_changed(&mut self) {
        self.sessions_changed = true;
    }
}

fn meta(id: &str, parent: Option<&str>, branched_from_seq: Option<u64>) -> SessionMeta {
    SessionMeta {
        id: SessionId::new(id),
        name: Some(format!("Session {id}")),
        cwd: PathBuf::from("/work"),
        git_branch: None,
        git_dirty: None,
        created_at_ms: 1,
        updated_at_ms: 2,
        model: ModelRoute::new("mock", "m"),
        effort: Effort::Medium,
        auto_effort: pled_harness_types::AutoEffortMode::Off,
        mode: Mode::Build,
        first_prompt: None,
        zdr: false,
        pinned: false,
        fusion: None,
        attached: Vec::new(),
        parent_session: parent.map(SessionId::new),
        branched_from_seq,
    }
}

fn snapshot_for(meta: SessionMeta) -> SessionSnapshot {
    SessionSnapshot {
        meta,
        agents: Vec::new(),
        next_agent: None,
        plan: Plan::default(),
        tasks: Vec::new(),
        usage: UsageTotals::default(),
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
        seq: 1,
    }
}

#[test]
fn session_cloned_updates_list_switches_and_delivers_prefill_after_attach() {
    let dir = tempfile::tempdir().expect("temp cache dir");
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    state.cache = crate::cache::DiskCache::new(dir.path().to_path_buf());
    state.sessions.push(meta("src", None, None));
    state.set_pending_branch_prefill("edited question".into());
    let mut hooks = RecordingHooks::default();

    let cloned = meta("branch-1", Some("src"), Some(3));
    let actions = handle_reply(
        Ok(Reply::SessionCloned {
            meta: cloned.clone(),
        }),
        &mut state,
        None,
        &mut hooks,
    );

    assert!(hooks.sessions_changed);
    assert!(
        hooks.prompt_insertions.is_empty(),
        "wait until attach lands"
    );
    assert_eq!(state.sessions[0].id, cloned.id);
    assert_eq!(
        actions,
        vec![Action::SwitchSession {
            attach: Attach::Resume {
                session: cloned.id.clone(),
            },
        }]
    );

    // Simulate attach completing for the new branch.
    let attach = Attach::Resume {
        session: cloned.id.clone(),
    };
    let context = state.begin_attach(attach.clone());
    let token = state.pending_attach_token().expect("pending attach token");
    state.set_pending_attach_client_epoch(1);
    let client_context = ClientEventContext {
        connection_epoch: 0,
        session_epoch: 1,
        session: Some(cloned.id.clone()),
    };
    let _ = fold_attach_finished(
        &mut state,
        context,
        token,
        client_context.clone(),
        client_context,
        attach,
        Ok(snapshot_for(cloned)),
        &mut hooks,
    );

    assert_eq!(hooks.prompt_insertions, vec!["edited question"]);
    assert!(state.pending_branch_prefill.is_none());
}

#[test]
fn clone_error_clears_unbound_branch_prefill() {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    state.set_pending_branch_prefill("draft".into());
    let mut hooks = RecordingHooks::default();

    let actions = handle_reply(
        Err(ClientError::Daemon("clone failed".into())),
        &mut state,
        None,
        &mut hooks,
    );
    assert!(actions.is_empty());
    assert!(state.pending_branch_prefill.is_none());
}

#[test]
fn clone_request_does_not_require_an_attached_session() {
    assert!(!super::request_needs_session(
        &pled_harness_types::Request::CloneSession {
            session: SessionId::new("src"),
            upto_item_seq: None,
            exclusive: false,
            name: None,
        }
    ));
    assert!(!super::request_needs_session(
        &pled_harness_types::Request::RemoteStartLocalPairing
    ));
}
