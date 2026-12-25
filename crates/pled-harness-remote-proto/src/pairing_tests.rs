use super::*;
use crate::keys::KeyPair;

fn key() -> PublicKey {
    *KeyPair::generate().unwrap().public()
}

fn open(book: &mut PairingBook, now: i64) -> PairingCode {
    book.open(now, "wss://relay.example", &key()).unwrap()
}

#[test]
fn a_code_round_trips_every_field() {
    let mut book = PairingBook::default();
    let host = key();
    let code = book
        .open(1_000, "wss://relay.example/v1/relay", &host)
        .unwrap();
    let text = code.encode();
    assert!(text.starts_with("pled://pair/1/"));
    let back = PairingCode::parse(&format!("  {text}\n")).unwrap();
    assert_eq!(back.relay_url, "wss://relay.example/v1/relay");
    assert_eq!(back.host_key, host);
    assert_eq!(*back.secret, *code.secret);
    assert_eq!(back.expires_at, 1_000 + REMOTE_PAIRING_TTL_SECS);
    assert_eq!(back.room_id(), room_id_hex(&host));
}

#[test]
fn damaged_codes_are_refused() {
    for bad in [
        "",
        "hello",
        "pled://pair/2/AAAA",
        "pled://pair/1/***",
        "pled://pair/1/AAAA",
    ] {
        assert!(PairingCode::parse(bad).is_err(), "{bad}");
    }
    // A relay address that is not wss:// or loopback tcp:// does not make it through either.
    let mut book = PairingBook::default();
    let code = book.open(0, "ws://relay.example", &key()).unwrap();
    assert!(PairingCode::parse(&code.encode()).is_err());
    let bad_tcp = book.open(0, "tcp://0.0.0.0:47321", &key()).unwrap();
    assert!(PairingCode::parse(&bad_tcp.encode()).is_err());

    // Loopback tcp:// round-trips cleanly.
    let local = book.open(100, "tcp://127.0.0.1:47321", &key()).unwrap();
    let parsed = PairingCode::parse(&local.encode()).unwrap();
    assert_eq!(parsed.relay_url, "tcp://127.0.0.1:47321");
}

#[test]
fn an_offer_expires_after_ten_minutes() {
    let mut book = PairingBook::default();
    let expires_at = open(&mut book, 100).expires_at;
    assert_eq!(expires_at, 100 + 600);
    assert!(book.secret(100 + 599).is_some());
    assert_eq!(book.expires_at(100 + 599), Some(700));
    assert!(book.secret(100 + 600).is_none());
    assert_eq!(
        book.expires_at(100),
        None,
        "an expired offer is gone for good"
    );
}

#[test]
fn a_secret_is_single_use() {
    let mut book = PairingBook::default();
    open(&mut book, 0);
    assert!(book.secret(1).is_some());
    book.consume();
    assert!(book.secret(2).is_none());
}

#[test]
fn a_new_offer_replaces_the_old_one() {
    let mut book = PairingBook::default();
    let first = open(&mut book, 0);
    let second = open(&mut book, 1);
    assert_ne!(*first.secret, *second.secret);
    assert_eq!(*book.secret(2).unwrap(), *second.secret);
}

#[test]
fn too_many_failed_handshakes_withdraw_the_offer() {
    let mut book = PairingBook::default();
    open(&mut book, 0);
    for _ in 0..MAX_FAILURES - 1 {
        book.failed();
        assert!(book.secret(1).is_some());
    }
    book.failed();
    assert!(book.secret(1).is_none());
}

#[test]
fn offer_id_guards_consume_and_failure_against_stale_handshakes() {
    let mut book = PairingBook::default();
    open(&mut book, 0);
    let (first_id, _) = book.offer(1).unwrap();
    open(&mut book, 2);
    let (second_id, _) = book.offer(3).unwrap();
    assert!(second_id > first_id);

    // Stale handshake consuming or failing the old offer must leave the new offer untouched.
    assert!(!book.consume_matching(first_id, 4));
    for _ in 0..MAX_FAILURES {
        book.failed_matching(first_id);
    }
    assert!(book.has_matching(second_id, 5));

    // Matching consume succeeds once and refuses a second consume.
    assert!(book.consume_matching(second_id, 5));
    assert!(!book.consume_matching(second_id, 5));
}
