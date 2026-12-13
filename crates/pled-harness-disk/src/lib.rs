//! What Pled Harness occupies on disk, by part, and the two safe clean-ups.
//!
//! [`scan`] walks the files Pled Harness owns and sums them into the categories of
//! `pled_harness_types::DiskCategory`. The layout comes from `pled_harness_config::Paths`: a directory
//! that mixes parts (the data dir holds the store, the images and a provider's files; the
//! state dir logs, task output and settings) is split by its entries, never reported as
//! one lump. The config dir is read entry by entry for the files Pled Harness names, because with
//! `PLED_CONFIG` or a bare `$XDG_CONFIG_HOME` it is not Pled Harness's alone.
//!
//! The walk never follows a symlink, counts allocated blocks on Unix, and stops at an entry
//! cap, a depth cap and a time budget; whatever it did not reach is flagged `partial`.
//! Nothing here keeps state between calls.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

mod actions;
mod allocated;
mod layout;
mod walk;

#[cfg(test)]
mod scan_tests;

use std::path::PathBuf;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_types::{DiskCategory, DiskUsage, now_ms};

pub use actions::{ClearOutcome, DiskError, clear_cache, delete_old_logs};
use layout::Cat;
use walk::Budget;

/// What to measure.
#[derive(Clone, Debug)]
pub struct Inputs {
    pub paths: Paths,
    /// Where plugins are installed (the config's first plugin dir, not a `Paths` fact).
    pub plugins_dir: Option<PathBuf>,
    /// The running binary, as `std::env::current_exe` reports it.
    pub exe: Option<PathBuf>,
}

/// Caps on one scan: every walk shares them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Directory entries looked at, all categories together.
    pub max_entries: usize,
    /// Directory levels below a category's root.
    pub max_depth: usize,
    /// Wall time for the whole scan.
    pub budget: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 250_000,
            max_depth: 12,
            budget: Duration::from_secs(4),
        }
    }
}

/// Measure everything Pled Harness keeps on disk. Blocking: run it off the async runtime.
pub fn scan(inputs: &Inputs, limits: &Limits) -> DiskUsage {
    let mut budget = Budget::new(limits);
    let mut sums = [Sum::default(); Cat::ALL.len()];
    for claim in layout::claims(inputs) {
        let sum = &mut sums[claim.cat.index()];
        if budget.exhausted() {
            // Not looked at: the category is at least what it shows.
            sum.partial = true;
            continue;
        }
        let tally = walk::walk(&claim.path, &mut budget);
        sum.bytes = sum.bytes.saturating_add(tally.bytes);
        sum.files = sum.files.saturating_add(tally.files);
        sum.partial |= tally.partial;
        if claim.reclaimable {
            sum.reclaimable = sum.reclaimable.saturating_add(tally.bytes);
        }
    }
    let categories: Vec<DiskCategory> = Cat::ALL
        .iter()
        .zip(sums)
        .map(|(cat, sum)| DiskCategory {
            id: cat.id().to_owned(),
            label: cat.label().to_owned(),
            path: layout::display_path(*cat, inputs)
                .to_string_lossy()
                .into_owned(),
            bytes: sum.bytes,
            files: sum.files,
            reclaimable: sum.reclaimable,
            partial: sum.partial,
        })
        .collect();
    let space = pled_harness_exec::resources::sampler::disk_space(&inputs.paths.data_dir);
    DiskUsage {
        partial: categories.iter().any(|c| c.partial),
        categories,
        free_bytes: space.map(|s| s.free),
        disk_bytes: space.map(|s| s.total),
        disk_path: inputs.paths.data_dir.to_string_lossy().into_owned(),
        scanned_at_ms: now_ms(),
        message: None,
    }
}

#[derive(Clone, Copy, Default)]
struct Sum {
    bytes: u64,
    files: u64,
    reclaimable: u64,
    partial: bool,
}
