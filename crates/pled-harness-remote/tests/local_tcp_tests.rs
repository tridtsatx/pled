//! Integration tests for loopback TCP + Noise transport and coexistence with the relay.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use pled_harness_relay::testing::TestRelay;
use pled_harness_remote::device::{self, DeviceIdentity};
use pled_harness_remote::keys::KeyPair;
use pled_harness_remote::noise::{Mode, device_begin_pair, device_begin_resume};
use pled_harness_remote::pairing::PairingCode;
use pled_harness_remote::pump::End;
use pled_harness_remote::tcp_frame;
use pled_harness_remote::{ConnOrigin, HostOptions, RemoteHost};
use pled_harness_types::RemoteLinkState;
use support::{echo_acceptor, wait_for};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

async fn echo(link: &mut device::DeviceLink, text: &[u8]) -> Vec<u8> {
    link.stream.write_all(text).await.unwrap();
    let mut back = vec![0u8; text.len()];
    tokio::time::timeout(Duration::from_secs(10), link.stream.read_exact(&mut back))
        .await
        .expect("echo timed out")
        .unwrap();
    back
}

async fn assert_silent_drop(mut stream: TcpStream) {
    let mut buf = [0u8; 64];
    let res = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf))
        .await
        .expect("server did not drop the connection promptly");
    match res {
        Ok(0) => {}
        Ok(n) => panic!(
            "expected silent drop with 0 bytes, got {n} bytes: {:?}",
            &buf[..n]
        ),
        Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => {}
        Err(err) => panic!("unexpected read error: {err}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn loopback_pairs_resumes_and_reconnects_without_relay() {
    let dir = tempfile::tempdir().unwrap();
    let served = Arc::new(Mutex::new(Vec::new()));
    let host = RemoteHost::spawn(
        HostOptions {
            dir: dir.path().join("remote"),
            enabled: false,
            relay_url: "wss://relay.invalid/v1/relay".into(),
            local_listen: Some("127.0.0.1:0".into()),
        },
        echo_acceptor(Arc::clone(&served)),
    )
    .unwrap();
    let handle = host.handle();
    let status = handle.status();
    assert!(!status.enabled);
    assert_eq!(status.link, RemoteLinkState::Off);
    let listen = status.local_listen.expect("bound local addr");
    assert!(listen.starts_with("127.0.0.1:") && !listen.ends_with(":0"));
    assert!(
        handle.start_pairing().is_err(),
        "relay pairing requires enabled"
    );

    let offer = handle.start_local_pairing().unwrap();
    assert_eq!(offer.relay_url, format!("tcp://{listen}"));
    let code = PairingCode::parse(&offer.code).unwrap();
    let (identity, mut link) = device::pair(&code, "Termux", now()).await.unwrap();
    assert_eq!(
        echo(&mut link, b"hello loopback\n").await,
        b"hello loopback\n"
    );
    assert_eq!(served.lock().unwrap()[0].origin, ConnOrigin::LocalTcp);

    let id_path = dir.path().join("device.json");
    identity.save(&id_path).unwrap();
    assert!(matches!(
        link.close().await,
        End::StreamClosed | End::Cancelled
    ));

    let loaded = DeviceIdentity::load(&id_path).unwrap().unwrap();
    let mut again = device::connect(&loaded).await.unwrap();
    assert_eq!(echo(&mut again, b"resumed kk\n").await, b"resumed kk\n");
    assert_eq!(served.lock().unwrap()[1].origin, ConnOrigin::LocalTcp);
    drop(again);
    host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn loopback_silently_drops_garbage_closed_offer_wrong_psk_and_unknown_key() {
    let dir = tempfile::tempdir().unwrap();
    let served = Arc::new(Mutex::new(Vec::new()));
    let host = RemoteHost::spawn(
        HostOptions {
            dir: dir.path().join("remote"),
            enabled: false,
            relay_url: "wss://relay.invalid/v1/relay".into(),
            local_listen: Some("127.0.0.1:0".into()),
        },
        echo_acceptor(Arc::clone(&served)),
    )
    .unwrap();
    let handle = host.handle();
    let addr = handle.status().local_listen.unwrap();

    // 1. Zero-length frame prefix -> silent drop.
    let mut s = TcpStream::connect(&addr).await.unwrap();
    s.write_all(&0u32.to_be_bytes()).await.unwrap();
    assert_silent_drop(s).await;

    // 2. Oversized length prefix -> silent drop.
    let mut s = TcpStream::connect(&addr).await.unwrap();
    s.write_all(&((tcp_frame::MAX_PAYLOAD as u32) + 1).to_be_bytes())
        .await
        .unwrap();
    assert_silent_drop(s).await;

    // 3. Garbage payload frame -> silent drop.
    let mut s = TcpStream::connect(&addr).await.unwrap();
    tcp_frame::write_frame(&mut s, b"not-a-noise-hello")
        .await
        .unwrap();
    assert_silent_drop(s).await;

    // 4. Pair attempt with no open offer -> silent drop (no REPLY_REFUSED).
    let offer = handle.start_local_pairing().unwrap();
    let code = PairingCode::parse(&offer.code).unwrap();
    handle.cancel_pairing();
    let device_kp = KeyPair::generate().unwrap();
    let (_init, msg1) = device_begin_pair(&device_kp, &code.host_key, &code.secret, "Bad").unwrap();
    let mut hello = vec![Mode::Pair as u8];
    hello.extend_from_slice(&msg1);
    let mut s = TcpStream::connect(&addr).await.unwrap();
    tcp_frame::write_frame(&mut s, &hello).await.unwrap();
    assert_silent_drop(s).await;

    // 5. Wrong PSK -> host closes with zero confirmation or error banner.
    let offer = handle.start_local_pairing().unwrap();
    let mut bad_code = PairingCode::parse(&offer.code).unwrap();
    let mut bad_secret = *bad_code.secret;
    bad_secret[0] ^= 0xff;
    bad_code.secret = zeroize::Zeroizing::new(bad_secret);
    let err = device::pair(&bad_code, "Intruder", now())
        .await
        .err()
        .unwrap();
    assert!(
        matches!(err, pled_harness_remote::RemoteError::PairingRefused(_)),
        "{err}"
    );
    assert!(handle.status().devices.is_empty());

    // 6. Resume with unknown static key -> silent drop.
    let unknown_kp = KeyPair::generate().unwrap();
    let (_init, msg1) = device_begin_resume(&unknown_kp, &code.host_key).unwrap();
    let mut resume_hello = vec![Mode::Resume as u8];
    resume_hello.extend_from_slice(&msg1);
    let mut s = TcpStream::connect(&addr).await.unwrap();
    tcp_frame::write_frame(&mut s, &resume_hello).await.unwrap();
    assert_silent_drop(s).await;

    assert!(served.lock().unwrap().is_empty());
    host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn relay_and_local_tcp_coexist_and_relay_toggle_preserves_local_session() {
    let relay = TestRelay::start().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let served = Arc::new(Mutex::new(Vec::new()));
    let host = RemoteHost::spawn(
        HostOptions {
            dir: dir.path().join("remote"),
            enabled: true,
            relay_url: relay.url(),
            local_listen: Some("127.0.0.1:0".into()),
        },
        echo_acceptor(Arc::clone(&served)),
    )
    .unwrap();
    let handle = host.handle();
    wait_for(&mut handle.subscribe(), |s| {
        s.link == RemoteLinkState::Connected && s.local_listen.is_some()
    })
    .await;

    let local_offer = handle.start_local_pairing().unwrap();
    let local_code = PairingCode::parse(&local_offer.code).unwrap();
    let (_local_id, mut local_link) = device::pair(&local_code, "Local", now()).await.unwrap();

    let relay_offer = handle.start_pairing().unwrap();
    let relay_code = PairingCode::parse(&relay_offer.code).unwrap();
    let (_relay_id, mut relay_link) = device::pair(&relay_code, "Relay", now()).await.unwrap();

    assert_eq!(echo(&mut local_link, b"local-1").await, b"local-1");
    assert_eq!(echo(&mut relay_link, b"relay-1").await, b"relay-1");

    {
        let origins: Vec<ConnOrigin> = served.lock().unwrap().iter().map(|p| p.origin).collect();
        assert!(origins.contains(&ConnOrigin::LocalTcp));
        assert!(origins.contains(&ConnOrigin::ExternalRemote));
    }

    // Turning external relay off must drop the relay session while keeping local TCP alive.
    handle.apply_settings(false, &relay.url());
    wait_for(&mut handle.subscribe(), |s| s.link == RemoteLinkState::Off).await;
    let relay_end = tokio::time::timeout(Duration::from_secs(10), relay_link.ended())
        .await
        .expect("relay session should end");
    assert!(
        matches!(relay_end, End::PeerClosed(_) | End::LinkLost),
        "{relay_end}"
    );

    assert_eq!(
        echo(&mut local_link, b"local-still-up").await,
        b"local-still-up"
    );
    assert!(handle.status().local_listen.is_some());

    drop(local_link);
    host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn start_local_pairing_fails_when_listener_is_not_bound() {
    let dir = tempfile::tempdir().unwrap();
    let served = Arc::new(Mutex::new(Vec::new()));
    let host = RemoteHost::spawn(
        HostOptions {
            dir: dir.path().join("remote"),
            enabled: false,
            relay_url: "wss://relay.invalid/v1/relay".into(),
            local_listen: None,
        },
        echo_acceptor(served),
    )
    .unwrap();
    let handle = host.handle();
    assert!(handle.status().local_listen.is_none());
    assert!(handle.start_local_pairing().is_err());
    host.shutdown().await;
}
