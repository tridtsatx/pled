//! The last resolver measurement on disk (`dns-pick.json`), reused for
//! [`super::selector::PICK_TTL`] when the candidates did not change.
//!
//! Cap: [`MAX_RANKED`] entries, error texts already truncated, file read only
//! up to [`MAX_FILE_BYTES`]. Invalidation: a different fingerprint or an
//! expired / future timestamp. Owner: the selector, which rewrites it after
//! every measurement.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::selector::PICK_TTL;

/// Most ranked candidates kept.
pub(crate) const MAX_RANKED: usize = 48;
const MAX_FILE_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ranked {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why a plain candidate that answered is not trusted (see `intercept`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intercepted: Option<String>,
}

impl Ranked {
    /// Order: trusted answers by latency, then intercepted ones, then failures.
    pub fn order_key(&self) -> (u8, u32) {
        let class = if self.error.is_some() || self.latency_ms.is_none() {
            2
        } else if self.intercepted.is_some() {
            1
        } else {
            0
        };
        (class, self.latency_ms.unwrap_or(u32::MAX))
    }

    /// Answered and not intercepted: lookups may go here.
    pub fn is_usable(&self) -> bool {
        self.error.is_none() && self.latency_ms.is_some() && self.intercepted.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PickCache {
    pub fingerprint: String,
    /// Unix seconds.
    pub measured_at: i64,
    pub ranking: Vec<Ranked>,
}

/// The cached measurement for `fingerprint`, when one exists and is younger
/// than the TTL at `now`.
pub(crate) fn load(path: &Path, fingerprint: &str, now: i64) -> Option<PickCache> {
    let mut cache: PickCache = crate::state_file::read_json(path, MAX_FILE_BYTES)?;
    let age = now.checked_sub(cache.measured_at)?;
    if cache.fingerprint != fingerprint || !(0..PICK_TTL.as_secs() as i64).contains(&age) {
        return None;
    }
    cache.ranking.truncate(MAX_RANKED);
    Some(cache)
}

pub(crate) fn save(path: &Path, cache: &PickCache) {
    let mut bounded = cache.clone();
    bounded.ranking.truncate(MAX_RANKED);
    if let Err(err) = crate::state_file::write_json(path, &bounded) {
        log::warn!("cannot save {}: {err}", path.display());
    }
}
