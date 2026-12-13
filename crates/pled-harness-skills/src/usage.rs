//! Which skills get loaded most: one small JSON file of counters.
//!
//! No in-memory state, no timer: a load reads the file, bumps one counter and
//! writes it back (temp file + rename); the prompt reads it once per frozen
//! prompt. Capped at [`USAGE_MAX_ENTRIES`] names (the least used leave first),
//! and a counter of a skill that no longer exists is simply never listed.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use crate::SkillRegistry;

/// Names kept in the file.
pub const USAGE_MAX_ENTRIES: usize = 256;

/// Serialises the read-modify-write of concurrent sessions in this process.
static WRITE: Mutex<()> = Mutex::new(());

type Counts = BTreeMap<String, u64>;

fn read(path: &Path) -> Counts {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write(path: &Path, counts: &Counts) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec(counts).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, path)
}

impl SkillRegistry {
    /// Count one load of `name`. A registry without a usage file counts
    /// nothing; a file that cannot be written is logged, never fatal.
    pub fn record_use(&self, name: &str) {
        let Some(path) = self.usage_path.as_deref() else {
            return;
        };
        let _guard = WRITE.lock().unwrap_or_else(|p| p.into_inner());
        let mut counts = read(path);
        *counts.entry(name.to_owned()).or_default() += 1;
        while counts.len() > USAGE_MAX_ENTRIES {
            let least = counts
                .iter()
                .filter(|(n, _)| n.as_str() != name)
                .min_by_key(|(_, c)| **c)
                .map(|(n, _)| n.clone());
            match least {
                Some(n) => counts.remove(&n),
                None => break,
            };
        }
        if let Err(err) = write(path, &counts) {
            log::warn!("skill usage not saved to {}: {err}", path.display());
        }
    }

    /// The most-loaded skills that still exist here, most used first (ties by
    /// name), at most `n`.
    pub(crate) fn most_used(&self, n: usize) -> Vec<String> {
        let Some(path) = self.usage_path.as_deref() else {
            return Vec::new();
        };
        let mut used: Vec<(String, u64)> = read(path)
            .into_iter()
            .filter(|(name, _)| self.get(name).is_some())
            .collect();
        used.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        used.into_iter().take(n).map(|(name, _)| name).collect()
    }
}
