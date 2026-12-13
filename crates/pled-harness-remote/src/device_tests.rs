use super::*;

use snow::params::CipherChoice;
use snow::resolvers::{CryptoResolver, DefaultResolver};

// Exercise storage with the existing authenticated cipher, without a relay or Android.
struct TestCipher([u8; 32]);

impl TestCipher {
    fn cipher(&self) -> Box<dyn snow::types::Cipher> {
        let mut cipher = DefaultResolver
            .resolve_cipher(&CipherChoice::ChaChaPoly)
            .unwrap();
        cipher.set(&self.0);
        cipher
    }
}

impl IdentityCipher for TestCipher {
    fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let nonce = crate::keys::random_bytes::<8>().unwrap();
        let mut sealed = vec![0; 8 + bytes.len() + 16];
        sealed[..8].copy_from_slice(&*nonce);
        let len = self.cipher().encrypt(
            u64::from_le_bytes(*nonce),
            b"device-test/1",
            bytes,
            &mut sealed[8..],
        );
        sealed.truncate(8 + len);
        Ok(sealed)
    }

    fn open(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        if bytes.len() < 24 {
            return Err("truncated".into());
        }
        let nonce = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        let mut plain = vec![0; bytes.len() - 8];
        let len = self
            .cipher()
            .decrypt(nonce, b"device-test/1", &bytes[8..], &mut plain)
            .map_err(|_| "authentication failed".to_owned())?;
        plain.truncate(len);
        Ok(plain)
    }
}

fn identity() -> DeviceIdentity {
    DeviceIdentity {
        name: "Private phone name".into(),
        relay_url: "wss://relay.example/v1/relay".into(),
        host_key: *KeyPair::from_private([9; KEY_LEN]).unwrap().public(),
        keypair: KeyPair::from_private([7; KEY_LEN]).unwrap(),
    }
}

fn assert_identity(actual: &DeviceIdentity, expected: &DeviceIdentity) {
    assert_eq!(actual.name, expected.name);
    assert_eq!(actual.relay_url, expected.relay_url);
    assert_eq!(actual.host_key, expected.host_key);
    assert_eq!(actual.public_key(), expected.public_key());
    assert_eq!(
        *actual.keypair.export_private(),
        *expected.keypair.export_private()
    );
}

#[test]
fn fresh_protected_save_encrypts_the_whole_identity_and_reopens_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote-device.json");
    let expected = identity();
    expected
        .save_protected(&path, &TestCipher([1; 32]))
        .unwrap();
    let sealed = std::fs::read(&path).unwrap();
    assert!(serde_json::from_slice::<IdentityFile>(&sealed).is_err());
    let private = b64(&[7; KEY_LEN]);
    for secret in [
        expected.name.as_bytes(),
        expected.relay_url.as_bytes(),
        private.as_bytes(),
    ] {
        assert!(!sealed.windows(secret.len()).any(|window| window == secret));
    }
    let loaded = DeviceIdentity::load_protected(&path, &TestCipher([1; 32]))
        .unwrap()
        .unwrap();
    assert_identity(&loaded, &expected);
    assert_eq!(std::fs::read(&path).unwrap(), sealed);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn legacy_identity_migrates_without_changing_pairing_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote-device.json");
    let expected = identity();
    expected.save(&path).unwrap();
    let legacy = std::fs::read(&path).unwrap();
    let migrated = DeviceIdentity::load_protected(&path, &TestCipher([2; 32]))
        .unwrap()
        .unwrap();
    assert_identity(&migrated, &expected);
    assert_ne!(std::fs::read(&path).unwrap(), legacy);
    assert!(DeviceIdentity::load(&path).is_err());
    assert_identity(
        &DeviceIdentity::load_protected(&path, &TestCipher([2; 32]))
            .unwrap()
            .unwrap(),
        &expected,
    );
}

enum Failure {
    Seal,
    Open,
    Mismatch,
}

impl IdentityCipher for Failure {
    fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            Self::Seal => Err("SECRET provider detail".into()),
            Self::Open | Self::Mismatch => TestCipher([3; 32]).seal(bytes),
        }
    }

    fn open(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            Self::Seal | Self::Open => Err("SECRET provider detail".into()),
            Self::Mismatch => {
                let mut plain = TestCipher([3; 32]).open(bytes)?;
                plain[0] ^= 1;
                Ok(plain)
            }
        }
    }
}

#[test]
fn sealing_or_verification_failure_preserves_legacy_and_existing_protected_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote-device.json");
    let expected = identity();
    for protected in [false, true] {
        if protected {
            expected
                .save_protected(&path, &TestCipher([3; 32]))
                .unwrap();
        } else {
            expected.save(&path).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        for failure in [Failure::Seal, Failure::Open, Failure::Mismatch] {
            let error = expected.save_protected(&path, &failure).unwrap_err();
            assert!(!error.to_string().contains("SECRET"));
            assert_eq!(std::fs::read(&path).unwrap(), before);
            let error = DeviceIdentity::load_protected(&path, &failure)
                .err()
                .unwrap();
            assert!(!error.to_string().contains("SECRET"));
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
    }
}

#[test]
fn failed_atomic_migration_preserves_the_original_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote-device.json");
    identity().save(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    std::fs::create_dir(path.with_extension("tmp")).unwrap();
    assert!(DeviceIdentity::load_protected(&path, &TestCipher([4; 32])).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn corrupt_or_wrong_key_ciphertext_never_falls_back_to_plaintext() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote-device.json");
    identity()
        .save_protected(&path, &TestCipher([5; 32]))
        .unwrap();
    let sealed = std::fs::read(&path).unwrap();
    assert!(DeviceIdentity::load_protected(&path, &TestCipher([6; 32])).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), sealed);
    for position in [0, PROTECTED_HEADER.len() - 1, sealed.len() - 1] {
        let mut damaged = sealed.clone();
        damaged[position] ^= 1;
        std::fs::write(&path, &damaged).unwrap();
        assert!(DeviceIdentity::load_protected(&path, &TestCipher([5; 32])).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), damaged);
    }
    std::fs::write(&path, &sealed[..PROTECTED_HEADER.len()]).unwrap();
    assert!(DeviceIdentity::load_protected(&path, &TestCipher([5; 32])).is_err());
}

#[test]
fn invalid_legacy_identity_is_not_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote-device.json");
    for bytes in [
        b"{ broken".as_slice(),
        br#"{"name":"phone","relay_url":"wss://relay.example","host_key":"AA","private_key":"AA"}"#,
        br#"{"name":"phone","relay_url":"file:///private","host_key":"CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk","private_key":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc"}"#,
    ] {
        std::fs::write(&path, bytes).unwrap();
        assert!(DeviceIdentity::load_protected(&path, &TestCipher([7; 32])).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn missing_identity_does_not_require_a_working_cipher_or_create_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote-device.json");
    assert!(
        DeviceIdentity::load_protected(&path, &Failure::Open)
            .unwrap()
            .is_none()
    );
    assert!(!path.exists());
    for failure in [Failure::Seal, Failure::Open, Failure::Mismatch] {
        assert!(identity().save_protected(&path, &failure).is_err());
        assert!(!path.exists());
    }
}
