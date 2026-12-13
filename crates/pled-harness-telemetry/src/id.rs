//! The anonymous id: 256 random bits as lowercase hex ([`ID_HEX_LEN`] digits). It is the
//! only key to the stored reports, so it lives in a 0600 file of its own.

use std::path::Path;

use pled_harness_telemetry_wire::{ID_HEX_LEN, valid_id};

use crate::files::write_private;

/// A fresh random id.
pub fn generate() -> String {
    let bytes: [u8; ID_HEX_LEN / 2] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The id stored at `path`, if it holds a valid one.
pub fn load(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let id = text.trim();
    valid_id(id).then(|| id.to_string())
}

/// Store `id` at `path`.
pub fn store(path: &Path, id: &str) -> std::io::Result<()> {
    write_private(path, id.as_bytes())
}
