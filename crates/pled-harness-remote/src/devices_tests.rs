use super::*;
use crate::keys::KeyPair;

fn key() -> PublicKey {
    *KeyPair::generate().unwrap().public()
}

#[test]
fn a_paired_device_survives_a_reload_and_the_file_is_private() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = DeviceStore::load(tmp.path()).unwrap();
    let public = key();
    let record = store.upsert("  Pixel 9\n", &public, 1_000).unwrap();
    assert_eq!(record.name, "Pixel 9");
    store.touch(&record.id(), 2_000).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(tmp.path().join("devices.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let reloaded = DeviceStore::load(tmp.path()).unwrap();
    let device = reloaded.get(&record.id()).unwrap();
    assert_eq!(device.public, public);
    assert_eq!(device.paired_at, 1_000);
    assert_eq!(device.last_seen, Some(2_000));
}

#[test]
fn rename_and_revoke_work_by_id() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = DeviceStore::load(tmp.path()).unwrap();
    let record = store.upsert("a", &key(), 1).unwrap();
    assert!(store.rename(&record.id(), "Tablet").unwrap());
    assert!(!store.rename("nope", "x").unwrap());
    assert_eq!(store.get(&record.id()).unwrap().name, "Tablet");
    assert!(store.revoke(&record.id()).unwrap().is_some());
    assert!(store.revoke(&record.id()).unwrap().is_none());
    assert!(store.public_keys().is_empty());
    assert!(DeviceStore::load(tmp.path()).unwrap().devices().is_empty());
}

#[test]
fn pairing_the_same_key_again_renames_and_keeps_the_first_pairing_time() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = DeviceStore::load(tmp.path()).unwrap();
    let public = key();
    store.upsert("old", &public, 10).unwrap();
    let again = store.upsert("new", &public, 99).unwrap();
    assert_eq!(again.name, "new");
    assert_eq!(again.paired_at, 10);
    assert_eq!(store.devices().len(), 1);
}

#[test]
fn the_device_list_is_capped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = DeviceStore::load(tmp.path()).unwrap();
    for i in 0..REMOTE_MAX_DEVICES {
        store.upsert(&format!("d{i}"), &key(), 1).unwrap();
    }
    let refused = store.upsert("one too many", &key(), 1).unwrap_err();
    assert!(
        matches!(refused, RemoteError::PairingRefused(_)),
        "{refused}"
    );
    assert_eq!(store.devices().len(), REMOTE_MAX_DEVICES);
}

#[test]
fn a_damaged_file_is_an_error_and_is_left_alone() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("devices.json"), "{ not json").unwrap();
    assert!(DeviceStore::load(tmp.path()).is_err());
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("devices.json")).unwrap(),
        "{ not json"
    );
}

#[test]
fn names_are_cleaned() {
    assert_eq!(sanitize_name(""), "Device");
    assert_eq!(sanitize_name("\u{7}\n"), "Device");
    assert_eq!(
        sanitize_name(&"x".repeat(200)).chars().count(),
        REMOTE_DEVICE_NAME_MAX_CHARS
    );
    assert_eq!(sanitize_name("My\tphone"), "Myphone");
}
