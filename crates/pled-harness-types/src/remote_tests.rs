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
        " https://pled.sh",
        "wss://rc.pled.sh/v1/relay ",
        " https://rc.pled.sh/v1/relay\n",
        "https://pled.sh",
        "ws://rc.pled.sh/v1/relay",
        "ws://0:0:0:0:0:0:0:1:9000",
        "ws://[::ffff:127.0.0.1]:9000",
        "ws://localhost.evil.example/v1/relay",
        "wss://",
        "wss://:443/path",
        "wss://host:0/path",
        "wss://host:99999/path",
        "wss://host\\evil/v1",
        "wss://[::1/v1",
        "wss://host]/v1",
        "wss://host/v1?x=1",
        "wss://host/v1#frag",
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

#[test]
fn remote_status_local_listen_defaults_and_omits_none() {
    let legacy = serde_json::json!({
        "enabled": false,
        "link": "off",
        "relay_url": "wss://rc.pled.sh/v1/relay",
    });
    let parsed: RemoteStatus = serde_json::from_value(legacy).unwrap();
    assert_eq!(parsed.local_listen, None);
    let encoded = serde_json::to_value(&parsed).unwrap();
    assert!(encoded.get("local_listen").is_none());

    let with_listen = RemoteStatus {
        local_listen: Some("127.0.0.1:47321".into()),
        ..parsed
    };
    let encoded = serde_json::to_value(&with_listen).unwrap();
    assert_eq!(encoded["local_listen"], "127.0.0.1:47321");
    assert_eq!(
        serde_json::from_value::<RemoteStatus>(encoded).unwrap(),
        with_listen
    );
}

#[test]
fn remote_urls_accept_relay_or_strict_loopback_tcp() {
    for ok in [
        "wss://rc.pled.sh/v1/relay",
        "ws://127.0.0.1:9000/v1/relay",
        "ws://[::1]:9000",
        "tcp://127.0.0.1:47321",
        "tcp://localhost:8080",
        "tcp://[::1]:47321",
    ] {
        assert_eq!(validate_remote_url(ok), Ok(()), "{ok}");
    }
    for bad in [
        "",
        "tcp://0.0.0.0:47321",
        "tcp://192.168.1.2:47321",
        "tcp://example.com:47321",
        "tcp://127.0.0.2:47321",
        "tcp://localhost.evil.example:47321",
        "tcp://[::ffff:127.0.0.1]:47321",
        "tcp://[0:0:0:0:0:0:0:1]:47321",
        "tcp://127.0.0.1",
        "tcp://localhost",
        "tcp://[::1]",
        "tcp://127.0.0.1:0",
        "tcp://[::1]:0",
        "tcp://127.0.0.1:65536",
        "tcp://127.0.0.1:47321/path",
        "tcp://127.0.0.1:47321/",
        "tcp://127.0.0.1:47321?q=1",
        "tcp://127.0.0.1:47321#f",
        "tcp://user@127.0.0.1:47321",
        " tcp://127.0.0.1:47321",
        "tcp://127.0.0.1:47321 ",
        "tcp://127.0.0.1: 47321",
        "tcp://127.0.0.1:47321\n",
        "tcp://127.0.0.1:47321\\evil",
        "tcp://\\127.0.0.1:47321",
        "ws://example.com:8080",
    ] {
        assert!(validate_remote_url(bad).is_err(), "{bad}");
    }
    // `validate_relay_url` remains strict and rejects `tcp://`.
    assert!(validate_relay_url("tcp://127.0.0.1:47321").is_err());
}

#[test]
fn local_listen_requires_loopback_socket_addr_with_ephemeral_port_allowed() {
    for ok in [
        "127.0.0.1:0",
        "127.0.0.1:47321",
        "127.0.0.2:9000",
        "[::1]:0",
        "[::1]:47321",
    ] {
        assert!(validate_local_listen(ok).is_ok(), "{ok}");
    }
    assert_eq!(validate_local_listen("127.0.0.1:0").unwrap().port(), 0);
    for bad in [
        "",
        "0.0.0.0:0",
        "0.0.0.0:47321",
        "[::]:47321",
        "192.168.1.2:47321",
        "[::ffff:127.0.0.1]:47321",
        "localhost:47321",
        "127.0.0.1",
        "127.0.0.1:65536",
        " 127.0.0.1:47321",
        "127.0.0.1:47321 ",
        "127.0.0.1:47321\n",
    ] {
        assert!(validate_local_listen(bad).is_err(), "{bad}");
    }
}
