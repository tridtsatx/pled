use std::time::Duration;

use pled_harness_remote_proto::keys::{KeyPair, hex, room_id, room_id_hex};
use pled_harness_remote_proto::noise::{
    Kind, Mode, REPLY_OK, REPLY_REFUSED, Received, RekeyPolicy, host_begin_pair, host_resume,
};
use pled_harness_remote_proto::pairing::PairingBook;

use super::*;

fn unpack_frames(mut bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    while !bytes.is_empty() {
        let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        bytes = &bytes[4..];
        frames.push(bytes[..len].to_vec());
        bytes = &bytes[len..];
    }
    frames
}

#[test]
fn pair_resume_encrypt_decrypt_and_rekey_match_proto_host() {
    let host_kp = KeyPair::generate().unwrap();
    let room = room_id(host_kp.public());
    let mut book = PairingBook::default();
    let code = book
        .open(1_000, "wss://relay.example/v1/relay", host_kp.public())
        .unwrap();
    let encoded = code.encode();
    let parsed = parse_pairing_code(&encoded).unwrap();
    assert_eq!(parsed.host_key_hex, hex(host_kp.public()));
    assert_eq!(parsed.room_id, room_id_hex(host_kp.public()));
    assert_eq!(parsed.expires_at, 1_600);

    let device = generate_device_keypair().unwrap();
    let session = PairSession::new(&device.private_key_hex, "Web Test", &encoded, 1_010).unwrap();
    let first = session.first_message();
    assert_eq!(first[0], Mode::Pair as u8);

    let (responder, msg2) = host_begin_pair(&host_kp, &room, &first[1..]).unwrap();
    let mut reply = vec![REPLY_OK];
    reply.extend_from_slice(&msg2);
    let (msg3, mut device_tx) = session.handle_host_reply(&reply, 10_000).unwrap();
    let (mut host_tx, hello) = responder.finish(&msg3, &code.secret).unwrap();
    assert_eq!(hello.name, "Web Test");

    // Encrypt large payload and decrypt on host.
    let payload: Vec<u8> = (0..100_000).map(|i| (i % 251) as u8).collect();
    let packed = device_tx.encrypt_stream_packed(&payload, 10_000).unwrap();
    let mut reassembled = Vec::new();
    for frame in unpack_frames(&packed) {
        if let Received::Data(chunk) = host_tx.open(&frame).unwrap() {
            reassembled.extend(chunk);
        }
    }
    assert_eq!(reassembled, payload);

    // Host control frame decodes as tagged byte.
    let paired = host_tx.seal_control(Kind::Paired, "").unwrap();
    assert_eq!(
        device_tx.decrypt_frame_tagged(&paired).unwrap(),
        vec![Kind::Paired as u8]
    );

    // Manual clock rekey propagates cleanly.
    device_tx.set_rekey_policy(RekeyPolicy {
        messages: 1_000,
        age: Duration::from_secs(30),
    });
    assert!(device_tx.maybe_rekey(20_000).unwrap().is_none());
    let rekey = device_tx.maybe_rekey(40_000).unwrap().expect("rekey frame");
    assert_eq!(host_tx.open(&rekey).unwrap(), Received::Rekeyed);

    // Resume handshake with KK.
    let resume = ResumeSession::new(
        &device.private_key_hex,
        &parsed.host_key_hex,
        &parsed.room_id,
    )
    .unwrap();
    let rfirst = resume.first_message();
    assert_eq!(rfirst[0], Mode::Resume as u8);
    let resumed = host_resume(&host_kp, &room, &[hello.public], &rfirst[1..])
        .unwrap()
        .expect("known device resumes");
    let mut rreply = vec![REPLY_OK];
    rreply.extend_from_slice(&resumed.reply);
    let (ready_frame, mut rtx) = resume.handle_host_reply(&rreply, 50_000).unwrap();
    let mut rhost = resumed.transport;
    assert_eq!(rhost.open(&ready_frame).unwrap(), Received::Ready);

    let hi = rtx.encrypt_stream_packed(b"hello resume", 50_100).unwrap();
    let mut rdata = Vec::new();
    for frame in unpack_frames(&hi) {
        if let Received::Data(chunk) = rhost.open(&frame).unwrap() {
            rdata.extend(chunk);
        }
    }
    assert_eq!(rdata, b"hello resume");
}

#[test]
fn pair_rejects_impostor_host_and_refused_reply() {
    let host_kp = KeyPair::generate().unwrap();
    let impostor = KeyPair::generate().unwrap();
    let room = room_id(host_kp.public());
    let mut book = PairingBook::default();
    let code = book
        .open(1_000, "wss://relay.example", host_kp.public())
        .unwrap();
    let encoded = code.encode();
    let device = generate_device_keypair().unwrap();

    let session = PairSession::new(&device.private_key_hex, "Web", &encoded, 1_010).unwrap();
    let (_resp, msg2) = host_begin_pair(&impostor, &room, &session.first_message()[1..]).unwrap();
    let mut bad_reply = vec![REPLY_OK];
    bad_reply.extend_from_slice(&msg2);
    assert!(session.handle_host_reply(&bad_reply, 1_000).is_err());

    let session2 = PairSession::new(&device.private_key_hex, "Web", &encoded, 1_010).unwrap();
    let mut refused = vec![REPLY_REFUSED];
    refused.extend_from_slice(b"expired");
    let err = match session2.handle_host_reply(&refused, 1_000) {
        Ok(_) => panic!("expected refusal"),
        Err(err) => err,
    };
    assert!(err.contains("expired"), "{err}");
}
