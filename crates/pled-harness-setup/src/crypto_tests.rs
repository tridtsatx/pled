use super::*;

/// 2^10 instead of 2^18: debug-build scrypt at the real factor takes many seconds.
const TEST_WORK_FACTOR: u8 = 10;
const PLAIN: &str = "version = 1\n[[providers]]\nid = \"zai\"\napi_key = \"k-123456789012\"\n";

#[test]
fn round_trips_as_armored_text() {
    let armored = encrypt_with_work_factor(PLAIN, "correct horse", TEST_WORK_FACTOR).unwrap();
    assert!(armored.starts_with(ARMOR_BEGIN), "{armored}");
    assert!(armored.is_ascii());
    assert!(!armored.contains("k-123456789012"));
    assert!(is_encrypted(&format!("\n  {armored}")));
    assert!(!is_encrypted(PLAIN));
    assert_eq!(decrypt(&armored, "correct horse").unwrap(), PLAIN);
}

#[test]
fn a_wrong_passphrase_is_a_clear_error() {
    let armored = encrypt_with_work_factor(PLAIN, "correct horse", TEST_WORK_FACTOR).unwrap();
    let err = decrypt(&armored, "battery staple").unwrap_err();
    assert!(matches!(err, SetupError::WrongPassphrase), "{err:?}");
    assert_eq!(err.to_string(), "wrong passphrase");
}

#[test]
fn short_passphrases_are_refused() {
    assert!(matches!(
        encrypt(PLAIN, "1234567"),
        Err(SetupError::WeakPassphrase)
    ));
}

#[test]
fn a_damaged_file_fails_without_panicking() {
    let garbage = format!("{ARMOR_BEGIN}\nnot base64 at all\n-----END AGE ENCRYPTED FILE-----\n");
    assert!(matches!(
        decrypt(&garbage, "correct horse"),
        Err(SetupError::Decrypt(_))
    ));
}
