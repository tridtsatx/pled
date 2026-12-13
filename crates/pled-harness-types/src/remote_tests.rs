use super::*;

#[test]
fn relay_urls_must_be_wss_or_loopback_ws() {
    for ok in [
        "wss://rc.pled.sh/v1/relay",
        "wss://relay.example:8443",
        "ws://127.0.0.1:9000/v1/relay",
        "ws://localhost/v1/relay",
        "ws://[::1]:9000",
    ] {
        assert_eq!(validate_relay_url(ok), Ok(()), "{ok}");
    }
    for bad in [
        "",
        "https://pled.sh",
        "ws://rc.pled.sh/v1/relay",
        "wss://",
        "wss://:443/path",
        "wss://host/v1?x=1",
        "wss://user@host",
        "wss://ho st",
    ] {
        assert!(validate_relay_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_pairing_debug_form_hides_the_secret_and_the_code() {
    let pairing = RemotePairing {
        relay_url: "wss://r".into(),
        room_id: "room".into(),
        host_key: "hk".into(),
        secret: "SECRET".into(),
        expires_at: 1,
        code: "pled-pair:SECRET".into(),
    };
    let text = format!("{pairing:?}");
    assert!(!text.contains("SECRET"), "{text}");
}

#[test]
fn pairing_readiness_follows_the_switch_and_the_link() {
    let status = |enabled, link| RemoteStatus {
        enabled,
        link,
        ..RemoteStatus::default()
    };
    assert_eq!(
        status(false, RemoteLinkState::Connected).pair_readiness(),
        PairReadiness::Off
    );
    for link in [RemoteLinkState::Off, RemoteLinkState::Connecting] {
        assert_eq!(
            status(true, link).pair_readiness(),
            PairReadiness::Connecting
        );
    }
    assert_eq!(
        status(true, RemoteLinkState::Connected).pair_readiness(),
        PairReadiness::Ready
    );
    assert_eq!(
        status(true, RemoteLinkState::Retrying).pair_readiness(),
        PairReadiness::Unreachable
    );
}
