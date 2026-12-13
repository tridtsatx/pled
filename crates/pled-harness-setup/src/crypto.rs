//! Passphrase encryption of a setup file: age with an scrypt recipient, ASCII armor
//! (`-----BEGIN AGE ENCRYPTED FILE-----`), so the result is still text.

use age::DecryptError;
use age::secrecy::SecretString;

use crate::{MAX_BUNDLE_BYTES, SetupError};

#[cfg(test)]
#[path = "crypto_tests.rs"]
mod crypto_tests;

const ARMOR_BEGIN: &str = "-----BEGIN AGE ENCRYPTED FILE-----";
/// A shared file may sit in a public gist; shorter passphrases fall to brute force.
pub const MIN_PASSPHRASE_CHARS: usize = 8;
/// scrypt N = 2^18 (256 MiB, well under a second in a release build). Fixed rather
/// than age's per-machine target so a fast sender cannot produce a file a slow
/// receiver refuses.
const WORK_FACTOR: u8 = 18;
/// The most a received file may demand: 2^20 (1 GiB). age's own cap is the local
/// target + 4, which can reach 4 GiB on a fast machine — too much for a downloaded file.
const MAX_WORK_FACTOR: u8 = 20;

/// Whether `text` is an armored age file rather than plaintext TOML.
pub fn is_encrypted(text: &str) -> bool {
    text.trim_start().starts_with(ARMOR_BEGIN)
}

/// Encrypt `plaintext` under `passphrase` into armored text.
pub fn encrypt(plaintext: &str, passphrase: &str) -> Result<String, SetupError> {
    encrypt_with_work_factor(plaintext, passphrase, WORK_FACTOR)
}

pub(crate) fn encrypt_with_work_factor(
    plaintext: &str,
    passphrase: &str,
    log_n: u8,
) -> Result<String, SetupError> {
    if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(SetupError::WeakPassphrase);
    }
    let mut recipient = age::scrypt::Recipient::new(SecretString::from(passphrase.to_owned()));
    recipient.set_work_factor(log_n);
    age::encrypt_and_armor(&recipient, plaintext.as_bytes())
        .map_err(|e| SetupError::Encrypt(e.to_string()))
}

/// Decrypt an armored file; a wrong passphrase is [`SetupError::WrongPassphrase`].
pub fn decrypt(armored: &str, passphrase: &str) -> Result<String, SetupError> {
    if armored.len() > MAX_BUNDLE_BYTES {
        return Err(SetupError::TooLarge {
            max: MAX_BUNDLE_BYTES,
        });
    }
    let mut identity = age::scrypt::Identity::new(SecretString::from(passphrase.to_owned()));
    identity.set_max_work_factor(MAX_WORK_FACTOR);
    let plain = age::decrypt(&identity, armored.trim().as_bytes()).map_err(|e| match e {
        DecryptError::DecryptionFailed | DecryptError::KeyDecryptionFailed => {
            SetupError::WrongPassphrase
        }
        // No scrypt stanza: encrypted to an age key, not to a passphrase.
        DecryptError::NoMatchingKeys => {
            SetupError::Decrypt("it is not encrypted with a passphrase".to_owned())
        }
        other => SetupError::Decrypt(other.to_string()),
    })?;
    String::from_utf8(plain).map_err(|_| SetupError::NotUtf8)
}
