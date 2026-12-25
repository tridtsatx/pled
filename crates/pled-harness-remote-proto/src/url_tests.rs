use super::*;

#[test]
fn relay_url_accepts_wss_and_loopback_ws() {
    assert!(validate_relay_url("wss://relay.example/v1/relay").is_ok());
    assert!(validate_relay_url("wss://relay.example:8443/ws").is_ok());
    assert!(validate_relay_url("ws://127.0.0.1:9000/v1").is_ok());
    assert!(validate_relay_url("ws://localhost:9000").is_ok());
    assert!(validate_relay_url("ws://[::1]:9000").is_ok());
}

#[test]
fn relay_url_rejects_unsafe_forms() {
    for bad in [
        "",
        "ws://relay.example",
        "https://relay.example",
        "wss://relay.example?room=1",
        "wss://user@relay.example",
        "wss://relay.example#frag",
        "wss://relay.example\\bad",
        "wss://relay.example:0",
        "wss://[::1",
        "wss://::1:8080",
        " wss://relay.example",
    ] {
        assert!(validate_relay_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn remote_url_accepts_loopback_tcp_only() {
    assert!(validate_remote_url("tcp://127.0.0.1:47321").is_ok());
    assert!(validate_remote_url("tcp://localhost:47321").is_ok());
    assert!(validate_remote_url("tcp://[::1]:47321").is_ok());
    assert!(validate_remote_url("wss://relay.example").is_ok());
    for bad in [
        "tcp://0.0.0.0:47321",
        "tcp://192.168.1.2:47321",
        "tcp://127.0.0.1:0",
        "tcp://127.0.0.1:47321/path",
        "tcp://127.0.0.1",
        "tcp://user@127.0.0.1:47321",
    ] {
        assert!(validate_remote_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn local_listen_requires_loopback_socket_addr() {
    assert!(validate_local_listen("127.0.0.1:0").is_ok());
    assert!(validate_local_listen("[::1]:47321").is_ok());
    assert!(validate_local_listen("0.0.0.0:47321").is_err());
    assert!(validate_local_listen("127.0.0.1").is_err());
    assert!(validate_local_listen("").is_err());
}
