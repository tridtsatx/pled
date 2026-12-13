//! The small private files telemetry keeps in the state directory.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Largest state file read back; a bigger one is treated as broken.
const MAX_FILE_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug)]
pub struct Files {
    /// The anonymous id, 16 hex digits.
    pub id: PathBuf,
    /// The period start, the counters and the last accepted report.
    pub state: PathBuf,
    /// Panics recorded since the last report.
    pub crashes: PathBuf,
    /// Today's heartbeat token and the next allowed attempt.
    pub heartbeat: PathBuf,
}

impl Files {
    pub fn in_dir(state_dir: &Path) -> Self {
        Self {
            id: state_dir.join("telemetry-id"),
            state: state_dir.join("telemetry-state.json"),
            crashes: state_dir.join("telemetry-crashes.json"),
            heartbeat: state_dir.join("heartbeat-token"),
        }
    }
}

/// Read `path` as JSON; `None` when it is missing, oversized or broken.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    serde_json::from_reader(std::io::BufReader::new(file)).ok()
}

/// Missing is distinct from unreadable; read at most `max_bytes + 1` bytes.
pub(crate) fn read_bounded(path: &Path, max_bytes: u64) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;

    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "heartbeat state is oversized",
        ));
    }
    Ok(Some(bytes))
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    write_private(path, &bytes)
}

/// Write `bytes` to `path` owner-only (0600 on Unix), through a sibling and a rename.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    pled_harness_sys::write_private_atomic(path, bytes)
}

/// Remove `path`; a missing file is not an error.
pub fn remove(path: &Path) {
    if let Err(err) = std::fs::remove_file(path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("cannot remove {}: {err}", path.display());
    }
}
