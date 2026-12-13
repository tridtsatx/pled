//! First run without a model: onboarding instead of an exit, then the picked
//! model's attach.

use std::path::PathBuf;

use pled_harness_client::{ClientError, ClientEventContext};
use pled_harness_types::{
    Attach, Config, Effort, Mode, ModelRoute, Plan, SessionId, SessionMeta, SessionSnapshot,
    UsageTotals,
};

use super::*;
use crate::state::{Focus, Overlay};

fn new_attach(model: Option<ModelRoute>) -> Attach {
    Attach::New {
        cwd: PathBuf::from("/tmp"),
        model,
        effort: None,
        mode: Some(Mode::Plan),
    }
}

fn snapshot(model: ModelRoute) -> SessionSnapshot {
    SessionSnapshot {
        meta: SessionMeta {
            id: SessionId::new("ses_first"),
            name: None,
            cwd: PathBuf::from("/tmp"),
            git_branch: None,
            git_dirty: None,
            created_at_ms: 1,
            updated_at_ms: 1,
            model,
            effort: Effort::Medium,
            mode: Mode::Plan,
            first_prompt: None,
            zdr: false,
            pinned: false,
            fusion: None,
        },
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

/// Start `attach` and fold its result as the background task would.
fn fold(
    state: &mut AppState,
    attach: Attach,
    result: Result<SessionSnapshot, ClientError>,
) -> Vec<Action> {
    let context = state.begin_attach(attach.clone());
    let token = state.pending_attach_token().expect("pending attach");
    state.attach_in_flight = true;
    fold_attach_finished(
        state,
        context,
        token,
        ClientEventContext::unscoped(),
        ClientEventContext::unscoped(),
        attach,
        result,
    )
}

#[test]
fn no_model_opens_the_picker_instead_of_exiting() {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    let attach = new_attach(None);
    let actions = fold(&mut state, attach.clone(), Err(ClientError::NoModel));

    assert!(!state.quit);
    assert!(state.attach_error.is_none());
    assert!(state.pending_attach.is_none());
    assert!(!state.awaiting_snapshot);
    assert_eq!(state.onboarding, Some(attach.clone()));
    assert!(matches!(
        state.connection,
        crate::state::Connection::Connected
    ));
    assert!(matches!(
        state.focus,
        Focus::Overlay(Overlay::ModelPalette { .. })
    ));
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Send(Request::ListAuth)))
    );
    let notices = |state: &AppState| {
        state
            .transcript
            .cells
            .iter()
            .filter(|cell| {
                matches!(&cell.kind, crate::state::transcript::CellKind::Item(
                    pled_harness_types::TranscriptKind::Notice { text, .. }
                ) if text.starts_with("no model configured"))
            })
            .count()
    };
    assert_eq!(notices(&state), 1);

    // A second refusal (picked nothing usable) does not repeat the notice.
    fold(&mut state, attach, Err(ClientError::NoModel));
    assert_eq!(notices(&state), 1);
}

#[test]
fn the_picked_model_retries_the_attach_and_becomes_the_default() {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    fold(&mut state, new_attach(None), Err(ClientError::NoModel));

    let route = ModelRoute::new("opencode", "big-pickle");
    let actions = state.model_switch_actions(route.clone(), Some(Effort::High), false);
    let [Action::SwitchSession { attach }] = actions.as_slice() else {
        panic!("expected one attach, got {actions:?}");
    };
    assert_eq!(
        attach,
        &Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: Some(route.clone()),
            effort: Some(Effort::High),
            mode: Some(Mode::Plan),
        }
    );

    fold(&mut state, attach.clone(), Ok(snapshot(route.clone())));
    assert!(state.onboarding.is_none());
    assert!(state.meta.is_some());
    assert!(state.config_check_want);
    let prefs = state.take_prefs_write().expect("prefs to write");
    assert_eq!(prefs.model, Some(route.to_string()));
    let recent = prefs.recent_models.expect("recents");
    assert_eq!(recent.first(), Some(&route.to_string()));
}

#[test]
fn another_failure_while_onboarding_keeps_the_client_up() {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    fold(&mut state, new_attach(None), Err(ClientError::NoModel));
    let route = ModelRoute::new("prov", "model");
    fold(
        &mut state,
        new_attach(Some(route)),
        Err(ClientError::Daemon("store: disk full".into())),
    );
    assert!(!state.quit);
    assert!(state.onboarding.is_some());
    assert!(matches!(
        state.connection,
        crate::state::Connection::Connected
    ));
}

#[test]
fn other_startup_failures_still_exit() {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    fold(
        &mut state,
        new_attach(None),
        Err(ClientError::Daemon("store: disk full".into())),
    );
    assert!(state.quit);
    assert!(state.onboarding.is_none());
}

fn devin_model(id: &str) -> pled_harness_types::ModelInfo {
    pled_harness_types::ModelInfo {
        route: ModelRoute::new("devin", id),
        display_name: id.to_string(),
        kind: pled_harness_types::ModelKind::Chat,
        ..Default::default()
    }
}

/// What the dispatcher does with each action while no session exists: the
/// attach goes out, a session-bound request waits in the pending queue.
fn dispatch_without_session(state: &mut AppState, actions: Vec<Action>) -> Vec<Attach> {
    let mut attaches = Vec::new();
    for action in actions {
        match action {
            Action::SwitchSession { attach } => attaches.push(attach),
            Action::Send(request) => state.pending_requests.push_back(request),
            other => panic!("unexpected action {other:?}"),
        }
    }
    attaches
}

#[test]
fn onboarding_on_fusion_starts_the_first_session_in_fusion() {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    state.models = vec![
        devin_model("fusion"),
        devin_model("opus"),
        devin_model("swe"),
    ];
    fold(&mut state, new_attach(None), Err(ClientError::NoModel));

    let choice = pled_harness_types::FusionChoice {
        provider: Some("devin".into()),
        lead: Some(ModelRoute::new("devin", "opus")),
        sidekick: Some(ModelRoute::new("devin", "swe")),
    };
    let actions = state.fusion_switch_actions(choice.clone());
    let attaches = dispatch_without_session(&mut state, actions);
    let [attach] = attaches.as_slice() else {
        panic!("expected one attach, got {attaches:?}");
    };

    let flushed = fold(
        &mut state,
        attach.clone(),
        Ok(snapshot(ModelRoute::new("devin", "opus"))),
    );
    assert!(
        flushed.contains(&Action::Send(Request::SetFusion {
            fusion: Some(choice)
        })),
        "the landed session asks for Fusion: {flushed:?}"
    );
}

#[test]
fn a_failed_fusion_attach_does_not_leak_fusion_onto_the_next_pick() {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    fold(&mut state, new_attach(None), Err(ClientError::NoModel));
    let choice = pled_harness_types::FusionChoice {
        provider: Some("devin".into()),
        lead: Some(ModelRoute::new("devin", "opus")),
        sidekick: Some(ModelRoute::new("devin", "swe")),
    };
    let actions = state.fusion_switch_actions(choice);
    let attaches = dispatch_without_session(&mut state, actions);
    let [attach] = attaches.as_slice() else {
        panic!("expected one attach, got {attaches:?}");
    };
    fold(
        &mut state,
        attach.clone(),
        Err(ClientError::Daemon("store: disk full".into())),
    );
    assert!(state.onboarding.is_some());

    let plain = ModelRoute::new("devin", "swe");
    let actions = state.model_switch_actions(plain.clone(), None, false);
    let attaches = dispatch_without_session(&mut state, actions);
    let [attach] = attaches.as_slice() else {
        panic!("expected one attach, got {attaches:?}");
    };
    let flushed = fold(&mut state, attach.clone(), Ok(snapshot(plain)));
    assert!(
        !flushed
            .iter()
            .any(|a| matches!(a, Action::Send(Request::SetFusion { .. }))),
        "no stale Fusion request: {flushed:?}"
    );
}
