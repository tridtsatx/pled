//! An attach the daemon refuses: a vanished session falls back to a new one, and
//! no attach error ever reports the connection as lost.

use std::path::PathBuf;

use pled_harness_client::{ClientError, ClientEventContext};
use pled_harness_types::{Attach, Config, SessionId};

use super::super::bg_response::{BgResponse, handle_bg_response};
use crate::action::Action;
use crate::state::{ClientState, Connection};

const MISSING: &str = "session not found: pled-attach-16-cli_b27500000000-20-pled-86ceb255-9038";

fn missing_session() -> Attach {
    Attach::Resume {
        session: SessionId::new("pled-attach-16-cli_b27500000000-20-pled-86ceb255-9038"),
    }
}

/// A connected client with `attach` pending and in flight, as after the first
/// `Connected` event of a launch.
fn pending(attach: &Attach) -> (ClientState, BgResponse<()>) {
    let mut state = ClientState::new(Config::default(), "test".into());
    state.cwd = PathBuf::from("/work/proj");
    state.connection = Connection::Connecting;
    state.event_connection_epoch = 1;
    let context = state.begin_attach(attach.clone());
    let token = state.pending_attach_token().unwrap_or_default();
    state.set_pending_attach_client_epoch(1);
    state.attach_in_flight = true;
    let client_context = ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: None,
    };
    let response = BgResponse::AttachFinished {
        context,
        token,
        request_client_context: client_context.clone(),
        client_context,
        attach: attach.clone(),
        result: Err(ClientError::Daemon(MISSING.into())),
    };
    (state, response)
}

#[test]
fn a_missing_session_opens_a_new_one_in_the_project_dir_without_an_error_card() {
    let (mut state, response) = pending(&missing_session());

    let actions = handle_bg_response(response, &mut state, &mut ());

    assert_eq!(
        actions,
        vec![Action::SwitchSession {
            attach: Attach::New {
                cwd: PathBuf::from("/work/proj"),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            }
        }]
    );
    assert!(state.pending_attach.is_none());
    assert!(!state.attach_in_flight);
    assert!(
        state.session.transcript.cells.is_empty(),
        "no error card in the transcript"
    );
    assert_eq!(state.toasts.len(), 1);
    assert_eq!(state.toasts[0].level, pled_harness_types::ToastLevel::Info);
}

#[test]
fn a_missing_session_attach_error_leaves_the_connection_connected() {
    let (mut state, response) = pending(&missing_session());

    handle_bg_response(response, &mut state, &mut ());

    assert!(matches!(state.connection, Connection::Connected));
}

#[test]
fn another_attach_error_keeps_the_connection_and_still_reports_the_failure() {
    let attach = Attach::New {
        cwd: PathBuf::from("/work/proj"),
        model: None,
        effort: None,
        mode: None,
        profile: None,
        max_turns: None,
        max_budget_usd: None,
    };
    let (mut state, mut response) = pending(&attach);
    if let BgResponse::AttachFinished { result, .. } = &mut response {
        *result = Err(ClientError::Daemon("attach admission failed".into()));
    }

    let actions = handle_bg_response(response, &mut state, &mut ());

    assert!(actions.is_empty());
    assert!(
        matches!(state.connection, Connection::Connected),
        "a daemon refusal is not a lost connection: {:?}",
        state.connection
    );
    assert!(state.transcript.cells.iter().any(|cell| matches!(
        &cell.kind,
        crate::state::CellKind::Item(pled_harness_types::TranscriptKind::Notice {
            level: pled_harness_types::ToastLevel::Error, text,
        }) if text.contains("attach admission failed")
    )));
    assert!(state.pending_attach.is_none());
}

#[test]
fn a_reconnect_that_finds_the_session_gone_queues_a_new_session_attach() {
    let attach = missing_session();
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    state.cwd = PathBuf::from("/work/proj");
    state.connection = Connection::Connected;
    state.event_connection_epoch = 1;
    state.begin_attach(attach.clone());
    state.set_pending_attach_client_epoch(1);

    assert!(state.apply_client_event(
        pled_harness_client::ClientEvent::AttachFailed {
            context: ClientEventContext {
                connection_epoch: 1,
                session_epoch: 1,
                session: None,
            },
            attach,
            reason: MISSING.into(),
        },
        std::time::Instant::now(),
    ));

    assert!(matches!(state.connection, Connection::Connected));
    assert_eq!(
        state.take_attach_fallback(),
        Some(Attach::New {
            cwd: PathBuf::from("/work/proj"),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
    );
    assert_eq!(state.take_attach_fallback(), None);
}

#[test]
fn an_attach_does_not_fetch_the_marketplace() {
    // The catalogue is a network fetch: only the view that shows it asks for it.
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    assert!(!state.config.plugins.marketplace.is_empty());
    let actions = super::post_attach_actions(&mut state, &());
    assert!(
        actions.iter().all(|a| !matches!(
            a,
            Action::Send(pled_harness_types::Request::BrowseMarketplace { .. })
        )),
        "{actions:?}"
    );
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Send(pled_harness_types::Request::ListPlugins))),
        "the installed plugins are still listed"
    );
}
