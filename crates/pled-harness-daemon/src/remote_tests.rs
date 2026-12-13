use super::*;

#[test]
fn an_unavailable_host_answers_every_remote_request_with_an_error() {
    let api = RemoteApi::default();
    for request in [
        RemoteRequest::Status,
        RemoteRequest::StartPairing,
        RemoteRequest::CancelPairing,
        RemoteRequest::Rename {
            device: "d".into(),
            name: "n".into(),
        },
        RemoteRequest::Revoke { device: "d".into() },
    ] {
        assert!(matches!(
            api.handle(request, &ConnectionOrigin::Local),
            Reply::Error { .. }
        ));
    }
    assert!(!api.keeps_daemon_alive());
}

#[test]
fn an_enabled_remote_with_an_unusable_relay_stays_off() {
    let mut config = RemoteConfig {
        enabled: true,
        relay_url: "ws://relay.example/v1/relay".into(),
    };
    assert!(!effective(&config).0);
    config.relay_url = "wss://relay.example/v1/relay".into();
    assert!(effective(&config).0);
    config.enabled = false;
    assert!(!effective(&config).0);
}

#[test]
fn origins_print_for_the_connection_log() {
    assert_eq!(ConnectionOrigin::Local.to_string(), "local");
    let remote = ConnectionOrigin::Remote(RemoteDevice {
        id: "abc".into(),
        name: "Pixel".into(),
    });
    assert_eq!(remote.to_string(), "remote:Pixel (abc)");
    assert!(remote.is_remote());
    assert!(!ConnectionOrigin::Local.is_remote());
}
