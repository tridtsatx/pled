use pled_harness_types::{Config, RemotePairing, RemoteStatus};

use super::*;
use crate::state::ClientState;

fn offer() -> Box<RemotePairing> {
    Box::new(RemotePairing {
        relay_url: "wss://relay.example/v1/relay".into(),
        room_id: "room".into(),
        host_key: "hk".into(),
        secret: "secret".into(),
        expires_at: 1_000,
        code: "pled://pair/1/AAAA".into(),
    })
}

fn open_status() -> Box<RemoteStatus> {
    Box::new(RemoteStatus {
        enabled: true,
        pairing_expires_at: Some(1_000),
        ..RemoteStatus::default()
    })
}

#[test]
fn an_offer_lives_until_the_daemon_says_none_is_open() {
    let mut state: ClientState = ClientState::new(Config::default(), "t".into());
    state.apply_remote_pairing(offer());
    state.apply_remote_status(open_status());
    assert!(state.remote_pairing.is_some());
    state.apply_remote_status(Box::new(RemoteStatus {
        enabled: true,
        ..RemoteStatus::default()
    }));
    assert!(
        state.remote_pairing.is_none(),
        "spent or expired: the QR goes"
    );
    assert!(state.remote_status.is_some());
}

#[test]
fn only_a_requested_offer_is_announced_in_the_transcript() {
    let mut state: ClientState = ClientState::new(Config::default(), "t".into());
    let before = state.transcript.cells.len();
    state.apply_remote_pairing(offer());
    assert_eq!(
        state.transcript.cells.len(),
        before,
        "the GUI's button prints nothing"
    );

    state.remote_announce = true;
    state.apply_remote_pairing(offer());
    assert_eq!(state.transcript.cells.len(), before + 1);
    assert!(!state.remote_announce);
}

#[test]
fn the_notice_carries_the_code_and_a_qr_block() {
    let text = pairing_notice(&offer());
    assert!(text.ends_with("pled://pair/1/AAAA"));
    assert!(text.contains('\u{2588}'), "{text}");
    assert!(text.lines().count() > 10);
}

fn status_with(enabled: bool, link: pled_harness_types::RemoteLinkState) -> Box<RemoteStatus> {
    Box::new(RemoteStatus {
        enabled,
        link,
        ..RemoteStatus::default()
    })
}

#[test]
fn a_remote_command_that_was_not_typed_sends_nothing() {
    let mut state: ClientState = ClientState::new(Config::default(), "t".into());
    state.remote_status = Some(status_with(
        true,
        pled_harness_types::RemoteLinkState::Connected,
    ));
    assert!(state.drive_remote_pairing().is_empty());
}

#[test]
fn remote_asks_for_the_status_then_opens_the_offer_when_the_link_is_up() {
    let mut state: ClientState = ClientState::new(Config::default(), "t".into());
    state.remote_pair = PairWait::Asked;
    assert_eq!(state.drive_remote_pairing(), vec![Request::RemoteStatus]);

    state.apply_remote_status(status_with(
        true,
        pled_harness_types::RemoteLinkState::Connecting,
    ));
    assert!(state.drive_remote_pairing().is_empty(), "still connecting");
    assert_eq!(state.remote_pair, PairWait::Asked);

    state.apply_remote_status(status_with(
        true,
        pled_harness_types::RemoteLinkState::Connected,
    ));
    assert_eq!(
        state.drive_remote_pairing(),
        vec![Request::RemoteStartPairing]
    );
    assert_eq!(state.remote_pair, PairWait::Idle);
    assert!(
        state.drive_remote_pairing().is_empty(),
        "the offer is asked once"
    );
}

#[test]
fn remote_turns_remote_control_on_once_and_waits_for_the_link() {
    let dir = tempfile::tempdir().unwrap();
    let mut state: ClientState = ClientState::new(Config::default(), "t".into());
    state.paths = pled_harness_config::Paths::under(dir.path());
    state.remote_pair = PairWait::Asked;
    state.apply_remote_status(status_with(false, pled_harness_types::RemoteLinkState::Off));

    assert!(state.drive_remote_pairing().is_empty());
    assert_eq!(state.remote_pair, PairWait::TurnedOn);
    let written = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(
        written.contains("[remote]") && written.contains("enabled = true"),
        "{written}"
    );

    // The daemon's report has not caught up yet: no second write, no offer.
    std::fs::remove_file(dir.path().join("config.toml")).unwrap();
    assert!(state.drive_remote_pairing().is_empty());
    assert!(!dir.path().join("config.toml").exists());

    state.apply_remote_status(status_with(
        true,
        pled_harness_types::RemoteLinkState::Connected,
    ));
    assert_eq!(
        state.drive_remote_pairing(),
        vec![Request::RemoteStartPairing]
    );
}

#[test]
fn remote_stops_waiting_when_the_relay_cannot_be_reached() {
    let mut state: ClientState = ClientState::new(Config::default(), "t".into());
    state.remote_pair = PairWait::TurnedOn;
    let before = state.transcript.cells.len();
    state.apply_remote_status(Box::new(RemoteStatus {
        enabled: true,
        link: pled_harness_types::RemoteLinkState::Retrying,
        detail: Some("connection refused".into()),
        ..RemoteStatus::default()
    }));
    assert!(state.drive_remote_pairing().is_empty());
    assert_eq!(state.remote_pair, PairWait::Idle);
    assert_eq!(state.transcript.cells.len(), before + 1);
}
