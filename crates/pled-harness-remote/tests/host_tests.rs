//! The host and the device client against the real relay (`pled-relay`) on 127.0.0.1.

mod support;

use std::time::Duration;

use pled_harness_relay::testing::TestRelay;
use pled_harness_remote::device::{self, DeviceIdentity};
use pled_harness_remote::pairing::PairingCode;
use pled_harness_remote::pump::End;
use pled_harness_remote::{RemoteError, keys};
use pled_harness_types::{REMOTE_MAX_DEVICES, RemoteLinkState};
use support::{Rig, contains, wait_for};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

async fn pair_new_device(rig: &Rig, name: &str) -> (DeviceIdentity, device::DeviceLink) {
    let offer = rig.handle.start_pairing().unwrap();
    let code = PairingCode::parse(&offer.code).unwrap();
    device::pair(&code, name, now()).await.unwrap()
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

#[tokio::test(flavor = "multi_thread")]
async fn off_by_default_means_no_connection_and_no_pairing() {
    let rig = Rig::new(false).await;
    let status = rig.wait_link(RemoteLinkState::Off).await;
    assert!(!status.enabled);
    assert!(
        status.room_id.is_none(),
        "no host key before the first enable"
    );
    assert!(!rig.relay.has_host());
    assert!(rig.handle.start_pairing().is_err());
    assert!(!rig.dir.path().join("remote").join("host.key").exists());
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_pairs_then_reconnects_with_its_key_and_the_relay_sees_no_plaintext() {
    let rig = Rig::connected().await;
    let status = rig.handle.status();
    assert!(status.room_id.is_some());

    let offer = rig.handle.start_pairing().unwrap();
    assert!(rig.handle.status().pairing_expires_at.is_some());
    let code = PairingCode::parse(&offer.code).unwrap();
    let (identity, mut link) = device::pair(&code, "Pixel 9", now()).await.unwrap();

    let marker = b"MARKER-plaintext-that-must-stay-secret\n";
    assert_eq!(echo(&mut link, marker).await, marker);

    let status = rig.handle.status();
    assert_eq!(status.devices.len(), 1);
    assert_eq!(status.devices[0].name, "Pixel 9");
    assert!(status.devices[0].connected);
    assert!(status.pairing_expires_at.is_none(), "the offer is spent");
    assert_eq!(rig.served.lock().unwrap()[0].device_name, "Pixel 9");

    // Persist the identity like the CLI does, then come back with KK.
    let path = rig.dir.path().join("device.json");
    identity.save(&path).unwrap();
    assert!(matches!(
        link.close().await,
        End::StreamClosed | End::Cancelled
    ));
    let identity = DeviceIdentity::load(&path).unwrap().unwrap();
    let mut again = device::connect(&identity).await.unwrap();
    assert_eq!(
        echo(&mut again, b"second session\n").await,
        b"second session\n"
    );
    let status = rig.handle.status();
    assert!(status.devices[0].last_seen.is_some());

    let seen = rig.relay.seen_bytes();
    assert!(rig.relay.frames() > 4);
    assert!(!contains(&seen, b"MARKER"), "plaintext reached the relay");
    assert!(
        !contains(&seen, b"second session"),
        "plaintext reached the relay"
    );
    drop(again);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_secret_is_refused_and_the_offer_stays_open() {
    let rig = Rig::connected().await;
    let offer = rig.handle.start_pairing().unwrap();
    let mut code = PairingCode::parse(&offer.code).unwrap();
    let mut wrong = *code.secret;
    wrong[0] ^= 0xff;
    code.secret = zeroize::Zeroizing::new(wrong);
    let error = device::pair(&code, "Intruder", now()).await.err().unwrap();
    assert!(matches!(error, RemoteError::PairingRefused(_)), "{error}");
    assert!(rig.handle.status().devices.is_empty());
    assert!(rig.handle.status().pairing_expires_at.is_some());

    // The real code still works afterwards.
    let right = PairingCode::parse(&offer.code).unwrap();
    device::pair(&right, "Phone", now()).await.unwrap();
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_works_once() {
    let rig = Rig::connected().await;
    let offer = rig.handle.start_pairing().unwrap();
    let code = PairingCode::parse(&offer.code).unwrap();
    device::pair(&code, "First", now()).await.unwrap();
    let error = device::pair(&code, "Second", now()).await.err().unwrap();
    assert!(matches!(error, RemoteError::Refused(_)), "{error}");
    assert_eq!(rig.handle.status().devices.len(), 1);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_offer_is_refused_by_the_host_and_by_the_device() {
    let rig = Rig::connected().await;
    // The host's offer is seventeen minutes old: the device sees it is long gone.
    let offer = rig.handle.start_pairing_at(now() - 1_020).unwrap();
    let code = PairingCode::parse(&offer.code).unwrap();
    assert!(code.expired(now()));
    let error = device::pair(&code, "Late", now()).await.err().unwrap();
    assert!(matches!(error, RemoteError::PairingRefused(_)), "{error}");

    // A code just past its expiry (a device clock a little ahead) still reaches the host,
    // which refuses it: the offer is gone there.
    let offer = rig.handle.start_pairing_at(now() - 660).unwrap();
    let mut code = PairingCode::parse(&offer.code).unwrap();
    let error = device::pair(&code, "Slightly late", now())
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RemoteError::Refused(_)), "{error}");

    code.expires_at = now() + 600;
    let error = device::pair(&code, "Liar", now()).await.err().unwrap();
    assert!(matches!(error, RemoteError::Refused(_)), "{error}");
    assert!(rig.handle.status().devices.is_empty());
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_a_device_ends_its_session_and_refuses_its_key() {
    let rig = Rig::connected().await;
    let (identity, mut link) = pair_new_device(&rig, "Tablet").await;
    assert_eq!(echo(&mut link, b"alive").await, b"alive");
    let id = rig.handle.status().devices[0].id.clone();

    rig.handle.revoke_device(&id).unwrap();
    let end = tokio::time::timeout(Duration::from_secs(10), link.ended())
        .await
        .expect("the session did not end");
    assert!(matches!(end, End::PeerClosed(_) | End::LinkLost), "{end}");
    assert!(rig.handle.status().devices.is_empty());

    let error = device::connect(&identity).await.err().unwrap();
    assert!(matches!(error, RemoteError::Refused(_)), "{error}");
    assert!(rig.handle.revoke_device(&id).is_err(), "already gone");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_can_be_renamed() {
    let rig = Rig::connected().await;
    let (_identity, _link) = pair_new_device(&rig, "Old name").await;
    let id = rig.handle.status().devices[0].id.clone();
    rig.handle.rename_device(&id, "  Kitchen tablet ").unwrap();
    assert_eq!(rig.handle.status().devices[0].name, "Kitchen tablet");
    assert!(rig.handle.rename_device("nope", "x").is_err());
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn big_writes_cross_in_noise_sized_pieces() {
    let rig = Rig::connected().await;
    let (_identity, link) = pair_new_device(&rig, "Big").await;
    let big: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    let (mut reader, mut writer) = tokio::io::split(link.stream);
    let sending = big.clone();
    let write = tokio::spawn(async move {
        writer.write_all(&sending).await.unwrap();
        writer
    });
    let mut back = vec![0u8; big.len()];
    tokio::time::timeout(Duration::from_secs(30), reader.read_exact(&mut back))
        .await
        .expect("big echo timed out")
        .unwrap();
    assert_eq!(back, big);
    let _ = write.await.unwrap();
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_remote_control_off_drops_the_link_and_the_sessions() {
    let rig = Rig::connected().await;
    let (_identity, mut link) = pair_new_device(&rig, "Phone").await;
    assert_eq!(echo(&mut link, b"x").await, b"x");

    rig.handle.apply_settings(false, &rig.relay.url());
    let status = rig.wait_link(RemoteLinkState::Off).await;
    assert!(!status.enabled);
    let end = tokio::time::timeout(Duration::from_secs(10), link.ended())
        .await
        .expect("the session did not end");
    assert!(matches!(end, End::PeerClosed(_) | End::LinkLost), "{end}");
    wait_for(&mut rig.handle.subscribe(), |s| {
        s.devices.iter().all(|d| !d.connected)
    })
    .await;
    assert!(rig.handle.start_pairing().is_err());

    rig.handle.apply_settings(true, &rig.relay.url());
    rig.wait_link(RemoteLinkState::Connected).await;
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_redials_after_the_relay_drops_it() {
    let mut rig = Rig::connected().await;
    let (identity, link) = pair_new_device(&rig, "Phone").await;
    drop(link);
    rig.relay.restart().await.unwrap();
    let status = rig.wait_link(RemoteLinkState::Retrying).await;
    assert!(status.detail.is_some());
    rig.wait_link(RemoteLinkState::Connected).await;
    let mut again = device::connect(&identity).await.unwrap();
    assert_eq!(echo(&mut again, b"back").await, b"back");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_device_list_has_a_cap() {
    let rig = Rig::connected().await;
    for i in 0..REMOTE_MAX_DEVICES {
        // Closed again at once: a host serves a handful of sessions at a time.
        let (_identity, link) = pair_new_device(&rig, &format!("d{i}")).await;
        drop(link);
    }
    let offer = rig.handle.start_pairing().unwrap();
    let code = PairingCode::parse(&offer.code).unwrap();
    let error = device::pair(&code, "one too many", now())
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RemoteError::PairingRefused(_)), "{error}");
    assert_eq!(rig.handle.status().devices.len(), REMOTE_MAX_DEVICES);
    // Making room lets the same offer finish.
    let id = rig.handle.status().devices[0].id.clone();
    rig.handle.revoke_device(&id).unwrap();
    device::pair(&code, "fits now", now()).await.unwrap();
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_room_is_derived_from_the_host_key() {
    let rig = Rig::connected().await;
    let offer = rig.handle.start_pairing().unwrap();
    let code = PairingCode::parse(&offer.code).unwrap();
    assert_eq!(offer.room_id, keys::room_id_hex(&code.host_key));
    assert_eq!(
        rig.handle.status().room_id.as_deref(),
        Some(offer.room_id.as_str())
    );
    assert_eq!(offer.host_key, keys::b64(&code.host_key));
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replayed_resume_hello_starts_no_session() {
    use futures::{SinkExt, StreamExt};
    use pled_harness_remote::noise::{Mode, device_begin_resume};
    use pled_harness_remote::relay_wire::{Role, endpoint};
    use tokio_tungstenite::tungstenite::Message;

    let rig = Rig::connected().await;
    let (identity, link) = pair_new_device(&rig, "Phone").await;
    drop(link);
    wait_for(&mut rig.handle.subscribe(), |s| {
        s.devices.iter().all(|d| !d.connected)
    })
    .await;
    let served_before = rig.served.lock().unwrap().len();

    // Whoever carried a real hello can send it again: build one and never follow it up.
    let host_key = identity.host_key;
    let keypair_hello = {
        // The identity's own key made this hello; reuse the device module for a second one.
        let (_initiator, msg1) = device_begin_resume(identity.keypair(), &host_key).unwrap();
        let mut hello = vec![Mode::Resume as u8];
        hello.extend_from_slice(&msg1);
        hello
    };
    let url = endpoint(&rig.relay.url(), &host_key, Role::Device);
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    socket
        .send(Message::Binary(keypair_hello.into()))
        .await
        .unwrap();
    // The host answers (it cannot tell yet) ...
    let answer = tokio::time::timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("no answer")
        .unwrap()
        .unwrap();
    assert!(matches!(answer, Message::Binary(_)));
    // ... but starts nothing without the device's ready message.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(rig.served.lock().unwrap().len(), served_before);
    assert!(rig.handle.status().devices.iter().all(|d| !d.connected));
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_answers_the_relays_pings_while_otherwise_idle() {
    // The relay pings every 100 ms and drops a connection silent for 700 ms: a host that
    // did not answer would be cut off and go Retrying within the window.
    let relay = TestRelay::start_with(|cfg| {
        cfg.ping_interval = Duration::from_millis(100);
        cfg.idle_timeout = Duration::from_millis(700);
    })
    .await
    .unwrap();
    let rig = Rig::on(relay, true).await;
    rig.wait_link(RemoteLinkState::Connected).await;
    let mut changes = rig.handle.subscribe();
    let dropped = tokio::time::timeout(
        Duration::from_millis(2500),
        changes.wait_for(|status| status.link == RemoteLinkState::Retrying),
    )
    .await;
    assert!(dropped.is_err(), "the relay cut the idle host off");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_host_without_matching_token_is_refused_and_matching_token_replaces() {
    use futures::StreamExt;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::HeaderValue;

    let rig = Rig::connected().await;
    let room = rig.handle.status().room_id.expect("room id");
    let url = format!("{}?room={room}&role=host", rig.relay.url());

    // Impostor without the host token is rejected with 4003 and leaves the real host connected.
    let (mut impostor, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let msg = tokio::time::timeout(Duration::from_secs(5), impostor.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        matches!(&msg, tokio_tungstenite::tungstenite::Message::Close(Some(frame)) if u16::from(frame.code) == 4003),
        "expected close 4003, got {msg:?}"
    );
    assert_eq!(rig.handle.status().link, RemoteLinkState::Connected);

    // A host with the real host token (same host.key) replaces the first with 4002.
    let key_bytes = std::fs::read(rig.dir.path().join("remote").join("host.key")).unwrap();
    let priv_key: [u8; keys::KEY_LEN] = key_bytes.try_into().unwrap();
    let token = keys::host_auth_token(&priv_key);
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        keys::HOST_TOKEN_HEADER,
        HeaderValue::from_str(&token).unwrap(),
    );
    let (mut other, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let status = rig.wait_link(RemoteLinkState::Retrying).await;
    let detail = status.detail.unwrap_or_default();
    assert!(detail.contains("another host"), "{detail}");
    // The room stays with the replacement (the real host waits about a minute to retry).
    let hello = other.next().await.unwrap().unwrap();
    assert!(hello.is_binary());
    let mut changes = rig.handle.subscribe();
    let back = tokio::time::timeout(
        Duration::from_secs(3),
        changes.wait_for(|s| s.link == RemoteLinkState::Connected),
    )
    .await;
    assert!(back.is_err(), "the host retook the room at once");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_double_pair_allows_only_one_device() {
    let rig = Rig::connected().await;
    let offer = rig.handle.start_pairing().unwrap();
    let c1 = PairingCode::parse(&offer.code).unwrap();
    let c2 = PairingCode::parse(&offer.code).unwrap();
    let (r1, r2) = tokio::join!(
        device::pair(&c1, "First", now()),
        device::pair(&c2, "Second", now())
    );
    let successes = usize::from(r1.is_ok()) + usize::from(r2.is_ok());
    assert_eq!(successes, 1, "r1={} r2={}", r1.is_ok(), r2.is_ok());
    assert_eq!(rig.handle.status().devices.len(), 1);
    rig.finish().await;
}
