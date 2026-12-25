use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::{PairCommitError, SessionSlot, Settings, Shared};
use crate::keys::KeyPair;

#[test]
fn commit_pairing_allows_only_one_winner_for_same_offer() {
    let dir = tempfile::tempdir().unwrap();
    let shared = Shared::new(
        dir.path().to_path_buf(),
        Settings {
            enabled: true,
            relay_url: "ws://127.0.0.1:1".into(),
        },
        None,
    )
    .unwrap();
    let host = shared.identity().unwrap();
    shared
        .with_pairing(|book| book.open(100, "ws://127.0.0.1:1", host.public()))
        .unwrap();
    let (offer_id, _) = shared.with_pairing(|book| book.offer(100)).unwrap();

    let d1 = *KeyPair::generate().unwrap().public();
    let d2 = *KeyPair::generate().unwrap().public();
    let s1 = Arc::clone(&shared);
    let s2 = Arc::clone(&shared);
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let b1 = Arc::clone(&barrier);
    let b2 = Arc::clone(&barrier);

    let t1 = std::thread::spawn(move || {
        b1.wait();
        s1.commit_pairing(offer_id, "one", &d1, 101)
    });
    let t2 = std::thread::spawn(move || {
        b2.wait();
        s2.commit_pairing(offer_id, "two", &d2, 101)
    });
    let r1 = t1.join().unwrap();
    let r2 = t2.join().unwrap();

    let wins = usize::from(r1.is_ok()) + usize::from(r2.is_ok());
    let closed = usize::from(matches!(r1, Err(PairCommitError::OfferClosed)))
        + usize::from(matches!(r2, Err(PairCommitError::OfferClosed)));
    assert_eq!(wins, 1);
    assert_eq!(closed, 1);
    assert_eq!(shared.status().devices.len(), 1);
}

#[test]
fn bind_device_rejects_stale_generation_cancelled_slot_and_revoked_device() {
    let dir = tempfile::tempdir().unwrap();
    let shared = Shared::new(
        dir.path().to_path_buf(),
        Settings {
            enabled: true,
            relay_url: "ws://127.0.0.1:1".into(),
        },
        None,
    )
    .unwrap();
    let pubkey = *KeyPair::generate().unwrap().public();
    let record = shared
        .with_devices(|devices| devices.upsert("Phone", &pubkey, 100))
        .unwrap();
    let id = record.id();

    let cancel = CancellationToken::new();
    let generation = shared.register_relay_session(0, cancel.clone(), 4).unwrap();
    assert!(!shared.bind_device(SessionSlot::Relay(0), generation + 1, &id));

    // Revoking cancels an already-bound slot and blocks later binding.
    assert!(shared.bind_device(SessionSlot::Relay(0), generation, &id));
    assert!(shared.revoke_device(&id).unwrap());
    assert!(cancel.is_cancelled());
    assert!(!shared.bind_device(SessionSlot::Relay(0), generation, &id));

    // Cancelled slot cannot bind even for a valid paired device.
    let record2 = shared
        .with_devices(|devices| devices.upsert("Tablet", &pubkey, 101))
        .unwrap();
    let cancel2 = CancellationToken::new();
    let gen2 = shared
        .register_relay_session(1, cancel2.clone(), 4)
        .unwrap();
    cancel2.cancel();
    assert!(!shared.bind_device(SessionSlot::Relay(1), gen2, &record2.id()));
}
