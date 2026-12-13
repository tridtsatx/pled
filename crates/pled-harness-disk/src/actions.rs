//! The two clean-ups that are safe to offer: the cache (everything in it is fetched or
//! derived again) and the rotated logs. Nothing else is ever deleted from here.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use pled_harness_config::Paths;
use pled_harness_config::logging::rotated_path;
use pled_harness_types::human_bytes;

use crate::Limits;
use crate::walk::{Budget, walk};

#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    /// `XDG_CACHE_HOME` and friends can be pointed anywhere; a cache dir that holds the
    /// store, the settings or the state is not a cache.
    #[error("the cache dir {} holds Pled Harness's data, state or config; not clearing it", .0.display())]
    CacheOverlaps(PathBuf),
    #[error("cannot read {}: {source}", .path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// What a clean-up did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClearOutcome {
    /// Files and directories removed (a directory counts once).
    pub removed: usize,
    /// Entries that could not be removed.
    pub failed: usize,
    /// Allocated bytes of what was removed, as measured before.
    pub freed_bytes: u64,
}

impl ClearOutcome {
    /// One line for the user: what went, what stayed.
    pub fn summary(&self, what: &str) -> String {
        let mut line = if self.removed == 0 && self.failed == 0 {
            format!("{what}: nothing to remove")
        } else {
            format!("{what}: freed {}", human_bytes(self.freed_bytes))
        };
        if self.failed > 0 {
            line.push_str(&format!(", {} could not be removed", self.failed));
        }
        line
    }
}

/// Measure then remove one entry; a directory goes with its contents, a symlink alone.
fn remove(path: &Path, outcome: &mut ClearOutcome) {
    let bytes = walk(path, &mut Budget::new(&Limits::default())).bytes;
    let is_dir = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    let result = if is_dir {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    match result {
        Ok(()) => {
            outcome.removed += 1;
            outcome.freed_bytes = outcome.freed_bytes.saturating_add(bytes);
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(_) => outcome.failed += 1,
    }
}

/// Empty the cache dir (the dir itself stays, with the `mcp` folder the daemon made at
/// start). Refuses a cache dir that contains the data or state dir or the config file.
pub fn clear_cache(paths: &Paths) -> Result<ClearOutcome, DiskError> {
    let cache = &paths.cache_dir;
    if cache.parent().is_none()
        || paths.data_dir.starts_with(cache)
        || paths.state_dir.starts_with(cache)
        || paths.config_file.starts_with(cache)
    {
        return Err(DiskError::CacheOverlaps(cache.clone()));
    }
    let entries = match std::fs::read_dir(cache) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(ClearOutcome::default());
        }
        Err(source) => {
            return Err(DiskError::Read {
                path: cache.clone(),
                source,
            });
        }
    };
    let mut outcome = ClearOutcome::default();
    for entry in entries.filter_map(Result::ok) {
        remove(&entry.path(), &mut outcome);
    }
    // The daemon made it at start and does not look again.
    if let Err(error) = std::fs::create_dir_all(paths.mcp_cache_dir()) {
        log::debug!("disk: cannot recreate the mcp cache dir: {error}");
    }
    Ok(outcome)
}

/// Delete `daemon.log.1`, `client.log.1` and `acp.log.1`; the live logs stay.
pub fn delete_old_logs(paths: &Paths) -> ClearOutcome {
    let mut outcome = ClearOutcome::default();
    for log in [paths.daemon_log(), paths.client_log(), paths.acp_log()] {
        remove(&rotated_path(&log), &mut outcome);
    }
    outcome
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod actions_tests;
