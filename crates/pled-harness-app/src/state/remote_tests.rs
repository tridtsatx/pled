use pled_harness_types::{Config, RemotePairing, RemoteStatus};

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
