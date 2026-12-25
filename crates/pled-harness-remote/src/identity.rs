//! The host's static key: created on first enable, kept in the state directory.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use crate::error::RemoteError;
use crate::files::{read_optional, write_private};
use crate::keys::{KEY_LEN, KeyPair};

const KEY_FILE: &str = "host.key";

/// The directory remote control keeps its files in, under the daemon's state dir.
pub fn remote_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("remote")
}

/// Loads the host key if there is one; `None` before remote control was first enabled.
pub fn load_existing(dir: &Path) -> Result<Option<KeyPair>, RemoteError> {
    let path = dir.join(KEY_FILE);
    let Some(bytes) = read_optional(&path)? else {
        return Ok(None);
    };
    let bytes = Zeroizing::new(bytes);
    if bytes.len() != KEY_LEN {
        return Err(RemoteError::Store {
            path,
            reason: format!("expected {KEY_LEN} bytes, found {}", bytes.len()),
        });
    }
    let mut private = Zeroizing::new([0u8; KEY_LEN]);
    private.copy_from_slice(&bytes);
    KeyPair::from_private(private).map(Some).map_err(Into::into)
}

/// Loads the host key, creating (and persisting) it when there is none.
pub fn load_or_create(dir: &Path) -> Result<KeyPair, RemoteError> {
    if let Some(pair) = load_existing(dir)? {
        return Ok(pair);
    }
    let pair = KeyPair::generate()?;
    write_private(&dir.join(KEY_FILE), &*pair.export_private())?;
    Ok(pair)
}

#[cfg(test)]
#[path = "identity_tests.rs"]
mod identity_tests;
