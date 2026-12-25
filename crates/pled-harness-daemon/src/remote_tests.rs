use std::time::{Duration, Instant};

use super::*;
use crate::idle_schedule::IdleSchedule;

#[test]
fn an_unavailable_host_answers_every_remote_request_with_an_error() {
    let api = RemoteApi::default();
    for request in [
        RemoteRequest::Status,
        RemoteRequest::StartPairing,
        RemoteRequest::StartLocalPairing,
        RemoteRequest::CancelPairing,
        RemoteRequest::Rename {
            device: "d".into(),
            name: "n".into(),
        },
        RemoteRequest::Revoke { device: "d".into() },
    ] {
        assert!(matches!(
            api.handle(request, &ConnectionOrigin::LocalSocket),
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
        local_listen: None,
        allowed_roots: Vec::new(),
    };
    assert!(!effective(&config).0);
    config.relay_url = "wss://relay.example/v1/relay".into();
    assert!(effective(&config).0);
    config.enabled = false;
    assert!(!effective(&config).0);
}

#[test]
fn invalid_local_listen_is_rejected() {
    let bad = RemoteConfig {
        local_listen: Some("0.0.0.0:47321".into()),
        ..RemoteConfig::default()
    };
    assert_eq!(effective_local_listen(&bad), None);
    let ok = RemoteConfig {
        local_listen: Some("127.0.0.1:0".into()),
        ..RemoteConfig::default()
    };
    assert_eq!(effective_local_listen(&ok).as_deref(), Some("127.0.0.1:0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn local_listen_alone_does_not_keep_daemon_alive() {
    let dir = tempfile::tempdir().unwrap();
    let acceptor: Acceptor = Arc::new(|_stream, _peer| Box::pin(async {}));
    let host = RemoteHost::spawn(
        HostOptions {
            dir: dir.path().join("remote"),
            enabled: false,
            relay_url: "wss://relay.invalid/v1/relay".into(),
            local_listen: Some("127.0.0.1:0".into()),
        },
        acceptor,
    )
    .unwrap();
    let api = RemoteApi::default();
    let _ = api.host.set(host.handle());

    assert!(host.handle().status().local_listen.is_some());
    assert!(!host.handle().status().enabled);
    assert!(!api.keeps_daemon_alive());

    let t0 = Instant::now();
    let mut schedule = IdleSchedule::new(t0, Some(Duration::from_secs(300)));
    schedule.trimmed();
    schedule.set_remote_enabled(api.keeps_daemon_alive());
    schedule.observe(t0, 0, true, None);
    assert_eq!(
        schedule.next_deadline(),
        Some(t0 + Duration::from_secs(300))
    );
    assert!(schedule.due(t0 + Duration::from_secs(300)).shutdown);

    // Local TCP origin still cannot manage pairing or devices.
    let local_tcp = ConnectionOrigin::LocalTcp(RemoteDevice {
        id: "abc".into(),
        name: "App".into(),
    });
    assert!(matches!(
        api.handle(RemoteRequest::StartLocalPairing, &local_tcp),
        Reply::Error { .. }
    ));

    host.shutdown().await;
}

#[test]
fn origins_print_for_the_connection_log() {
    assert_eq!(ConnectionOrigin::LocalSocket.to_string(), "local");
    let local_tcp = ConnectionOrigin::LocalTcp(RemoteDevice {
        id: "def".into(),
        name: "Android".into(),
    });
    assert_eq!(local_tcp.to_string(), "local-tcp:Android (def)");
    assert!(local_tcp.is_remote());
    assert!(local_tcp.is_local_tcp());
    let remote = ConnectionOrigin::ExternalRemote(RemoteDevice {
        id: "abc".into(),
        name: "Pixel".into(),
    });
    assert_eq!(remote.to_string(), "remote:Pixel (abc)");
    assert!(remote.is_remote());
    assert!(!remote.is_local_tcp());
    assert!(!ConnectionOrigin::LocalSocket.is_remote());
}
