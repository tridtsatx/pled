use super::*;
use crate::keys::{random_bytes, room_id};

struct Rig {
    host: KeyPair,
    device: KeyPair,
    room: [u8; ROOM_ID_BYTES],
}

fn rig() -> Rig {
    let host = KeyPair::generate().unwrap();
    let room = room_id(host.public());
    Rig {
        host,
        device: KeyPair::generate().unwrap(),
        room,
    }
}

fn pair(
    rig: &Rig,
    secret: &Secret,
    host_secret: &Secret,
) -> Result<(Transport, Transport, PeerHello), ProtoError> {
    let (initiator, msg1) = device_begin_pair(&rig.device, rig.host.public(), secret, "Pixel 9")?;
    let (responder, msg2) = host_begin_pair(&rig.host, &rig.room, &msg1)?;
    let (msg3, device_side) = initiator.finish(&msg2)?;
    let (host_side, hello) = responder.finish(&msg3, host_secret)?;
    Ok((host_side, device_side, hello))
}

fn resume(rig: &Rig, known: &[PublicKey]) -> Option<(Transport, Transport, usize)> {
    let (initiator, msg1) = device_begin_resume(&rig.device, rig.host.public()).unwrap();
    let resumed = host_resume(&rig.host, &rig.room, known, &msg1).unwrap()?;
    let device_side = initiator.finish(&resumed.reply).unwrap();
    Some((resumed.transport, device_side, resumed.index))
}

fn deliver(from: &mut Transport, to: &mut Transport, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for frame in from.seal_stream(data).unwrap() {
        assert!(frame.len() <= MAX_NOISE_MESSAGE);
        if let Received::Data(bytes) = to.open(&frame).unwrap() {
            out.extend(bytes);
        }
    }
    out
}

#[test]
fn pairing_with_the_right_secret_hands_the_host_the_device_key_and_name() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, hello) = pair(&rig, &secret, &secret).unwrap();
    assert_eq!(&hello.public, rig.device.public());
    assert_eq!(hello.name, "Pixel 9");
    assert_eq!(
        deliver(&mut device, &mut host, b"list sessions\n"),
        b"list sessions\n"
    );
    assert_eq!(deliver(&mut host, &mut device, b"[]\n"), b"[]\n");
}

#[test]
fn pairing_with_the_wrong_secret_fails_at_the_third_message() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let other = random_bytes::<32>().unwrap();
    assert!(pair(&rig, &secret, &other).is_err());
}

#[test]
fn a_device_refuses_a_host_that_is_not_the_one_in_the_code() {
    let rig = rig();
    let impostor = KeyPair::generate().unwrap();
    let secret = random_bytes::<32>().unwrap();
    let (initiator, msg1) =
        device_begin_pair(&rig.device, rig.host.public(), &secret, "x").unwrap();
    let (_responder, msg2) = host_begin_pair(&impostor, &rig.room, &msg1).unwrap_or_else(|_| {
        panic!("the responder only needs the first message");
    });
    assert!(initiator.finish(&msg2).is_err());
}

#[test]
fn a_paired_device_resumes_with_kk_and_an_unknown_one_does_not() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    pair(&rig, &secret, &secret).unwrap();
    let stranger = KeyPair::generate().unwrap();
    let known = [*stranger.public(), *rig.device.public()];
    let (mut host, mut device, index) = resume(&rig, &known).expect("known device resumes");
    assert_eq!(index, 1);
    assert_eq!(deliver(&mut device, &mut host, b"hi"), b"hi");
    assert!(resume(&rig, &[*stranger.public()]).is_none());
    assert!(resume(&rig, &[]).is_none());
}

#[test]
fn a_resume_for_another_room_does_not_open() {
    let rig = rig();
    let other_room = [7u8; ROOM_ID_BYTES];
    let (_initiator, msg1) = device_begin_resume(&rig.device, rig.host.public()).unwrap();
    let known = [*rig.device.public()];
    assert!(
        host_resume(&rig.host, &other_room, &known, &msg1)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_long_stream_is_cut_into_messages_within_the_noise_limit() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    let data: Vec<u8> = (0..300_000).map(|i| (i % 253) as u8).collect();
    let frames = device.seal_stream(&data).unwrap();
    assert!(frames.len() >= 5, "{} frames", frames.len());
    assert!(frames.iter().all(|frame| frame.len() <= MAX_NOISE_MESSAGE));
    let mut out = Vec::new();
    for frame in frames {
        if let Received::Data(bytes) = host.open(&frame).unwrap() {
            out.extend(bytes);
        }
    }
    assert_eq!(out, data);
    assert!(device.seal_stream(&[]).unwrap().is_empty());
}

#[test]
fn the_sending_direction_rekeys_on_policy_and_the_peer_follows() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    device.set_rekey_policy(RekeyPolicy {
        messages: 3,
        age: Duration::from_secs(3600),
    });
    let mut rekeys = 0;
    let mut got = Vec::new();
    for round in 0..10u8 {
        for frame in device.seal_stream(&[round; 10]).unwrap() {
            match host.open(&frame).unwrap() {
                Received::Data(bytes) => got.extend(bytes),
                Received::Rekeyed => rekeys += 1,
                other => panic!("{other:?}"),
            }
        }
    }
    assert_eq!(got.len(), 100);
    assert!(rekeys >= 2, "{rekeys} rekeys");
    assert_eq!(deliver(&mut host, &mut device, b"ack"), b"ack");
}

#[test]
fn a_rekey_by_age_waits_for_the_next_send() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    device.set_rekey_policy(RekeyPolicy {
        messages: 1_000_000,
        age: Duration::ZERO,
    });
    assert_eq!(deliver(&mut device, &mut host, b"one"), b"one");
    let frames = device.seal_stream(b"two").unwrap();
    assert_eq!(frames.len(), 2, "a rekey notice, then the data");
    assert_eq!(host.open(&frames[0]).unwrap(), Received::Rekeyed);
    assert_eq!(
        host.open(&frames[1]).unwrap(),
        Received::Data(b"two".to_vec())
    );
}

#[test]
fn manual_clock_rekeys_deterministically_for_wasm() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    device.set_clock_ms(1_000);
    device.set_rekey_policy(RekeyPolicy {
        messages: 1_000,
        age: Duration::from_secs(60),
    });
    let frames = device.seal_stream_at(b"first", 1_000).unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(
        host.open(&frames[0]).unwrap(),
        Received::Data(b"first".to_vec())
    );
    assert!(device.maybe_rekey_at(50_000).unwrap().is_none());
    let rekey = device
        .maybe_rekey_at(61_000)
        .unwrap()
        .expect("rekey due at +60s");
    assert_eq!(host.open(&rekey).unwrap(), Received::Rekeyed);
    let frames = device.seal_stream_at(b"second", 61_500).unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(
        host.open(&frames[0]).unwrap(),
        Received::Data(b"second".to_vec())
    );
}

#[test]
fn a_replayed_dropped_or_reordered_message_ends_the_session() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    let _lost = device.seal_stream(b"a").unwrap();
    let second = device.seal_stream(b"b").unwrap().remove(0);
    assert!(host.open(&second).is_err());

    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    let first = device.seal_stream(b"a").unwrap().remove(0);
    assert!(host.open(&first).is_ok());
    assert!(host.open(&first).is_err());
}

#[test]
fn a_tampered_message_is_refused() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    let mut frame = device.seal_stream(b"payload").unwrap().remove(0);
    frame[2] ^= 0x01;
    assert!(host.open(&frame).is_err());
}

#[test]
fn control_messages_round_trip() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    let paired = host.seal_control(Kind::Paired, "").unwrap();
    assert_eq!(device.open(&paired).unwrap(), Received::Paired);
    let close = host.seal_control(Kind::Close, "revoked").unwrap();
    assert_eq!(
        device.open(&close).unwrap(),
        Received::Close("revoked".into())
    );
    let ready = device.seal_control(Kind::Ready, "").unwrap();
    assert_eq!(host.open(&ready).unwrap(), Received::Ready);
}

#[test]
fn non_empty_rekey_message_is_rejected() {
    let rig = rig();
    let secret = random_bytes::<32>().unwrap();
    let (mut host, mut device, _) = pair(&rig, &secret, &secret).unwrap();
    let forged = device.seal_one(Kind::Rekey, b"extra").unwrap();
    assert!(host.open(&forged).is_err());
}
