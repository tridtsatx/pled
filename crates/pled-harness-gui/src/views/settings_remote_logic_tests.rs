use pled_harness_types::{RemoteLinkState, RemotePairing, RemoteStatus};

use super::*;

fn offer(expires_at: i64) -> RemotePairing {
    RemotePairing {
        relay_url: "wss://r".into(),
        room_id: "r".into(),
        host_key: "k".into(),
        secret: "s".into(),
        expires_at,
        code: "c".into(),
    }
}

#[test]
fn the_link_line_names_the_state_and_the_reason() {
    let mut status = RemoteStatus::default();
    assert_eq!(link_line(&status), "Off");
    status.enabled = true;
    assert_eq!(link_line(&status), "Starting…");
    status.link = RemoteLinkState::Connected;
    assert_eq!(link_line(&status), "Connected to the relay");
    status.link = RemoteLinkState::Retrying;
    status.detail = Some("connection refused".into());
    assert_eq!(
        link_line(&status),
        "Relay unreachable (connection refused); retrying"
    );
}

#[test]
fn an_offer_shows_until_the_daemon_closes_it_or_the_clock_passes_it() {
    let open = RemoteStatus {
        pairing_expires_at: Some(1_000),
        ..RemoteStatus::default()
    };
    let o = offer(1_000);
    assert!(offer_open(Some(&o), Some(&open), 999).is_some());
    assert!(offer_open(Some(&o), Some(&open), 1_000).is_none());
    assert!(offer_open(Some(&o), Some(&RemoteStatus::default()), 10).is_none());
    assert!(offer_open(Some(&o), None, 10).is_some());
    assert!(offer_open(None, Some(&open), 10).is_none());
}

#[test]
fn times_read_naturally() {
    assert_eq!(expiry_line(600, 0), "Expires in 10 min");
    assert_eq!(expiry_line(600, 541), "Expires in 59 s");
    assert_eq!(expiry_line(600, 700), "Expires in 0 s");
    assert_eq!(ago(100, 100), "just now");
    assert_eq!(ago(0, 125), "2 min ago");
    assert_eq!(ago(0, 7_300), "2 h ago");
    assert_eq!(ago(0, 200_000), "2 d ago");
    assert_eq!(
        device_detail(true, 0, None, 7_300),
        "paired 2 h ago · connected now"
    );
    assert_eq!(
        device_detail(false, 0, Some(7_200), 7_300),
        "paired 2 h ago · last seen 1 min ago"
    );
    assert_eq!(
        device_detail(false, 0, None, 30),
        "paired just now · never connected"
    );
}

fn status(enabled: bool, link: RemoteLinkState) -> RemoteStatus {
    RemoteStatus {
        enabled,
        link,
        ..RemoteStatus::default()
    }
}

#[test]
fn the_pair_button_is_enabled_with_remote_control_off() {
    assert_eq!(pair_button(None, false), PairButton::Waiting);
    assert_eq!(
        pair_button(Some(&status(false, RemoteLinkState::Off)), false),
        PairButton::Ready,
        "off no longer disables it: pressing turns Remote control on"
    );
    assert_eq!(
        pair_button(Some(&status(true, RemoteLinkState::Connected)), false),
        PairButton::Ready
    );
    assert_eq!(
        pair_button(Some(&status(true, RemoteLinkState::Connecting)), true),
        PairButton::Connecting
    );
}

#[test]
fn pairing_starts_once_the_relay_link_is_up_and_fails_when_it_is_not_reachable() {
    // The setting is written at once; the daemon's report lags behind it.
    assert_eq!(
        pair_step(true, &status(false, RemoteLinkState::Off)),
        PairStep::Wait
    );
    assert_eq!(
        pair_step(true, &status(true, RemoteLinkState::Off)),
        PairStep::Wait
    );
    assert_eq!(
        pair_step(true, &status(true, RemoteLinkState::Connecting)),
        PairStep::Wait
    );
    assert_eq!(
        pair_step(true, &status(true, RemoteLinkState::Connected)),
        PairStep::Start
    );
    let mut down = status(true, RemoteLinkState::Retrying);
    down.detail = Some("connection refused".into());
    assert_eq!(
        pair_step(true, &down),
        PairStep::Fail(
            "Could not reach the relay (connection refused). Check the connection and try again."
                .into()
        )
    );
    assert_eq!(
        pair_step(false, &status(true, RemoteLinkState::Connected)),
        PairStep::Abandon
    );
}

#[test]
fn the_hint_names_what_pairing_does() {
    assert!(pair_hint(false, false).contains("turns Remote control on"));
    assert_eq!(pair_hint(true, true), "Connecting to the relay…");
    assert_eq!(pair_hint(false, true), "Connecting to the relay…");
}
