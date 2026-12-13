//! What Pled Harness occupies on disk (`Request::DiskUsage`, `Reply::DiskUsage`).

use serde::{Deserialize, Serialize};

/// Category ids, in the order the daemon lists them. A client colours a category by its
/// position here, so the colour of "Images" does not move when "Logs" grows past it.
pub const DISK_CATEGORY_IDS: [&str; 13] = [
    "program",
    "sessions",
    "images",
    "memory",
    "plugins",
    "skills",
    "cache",
    "logs",
    "task_output",
    "providers",
    "state",
    "config",
    "other",
];

/// The category "Clear cache" empties.
pub const DISK_CACHE: &str = "cache";
/// The category "Delete old logs" trims (its rotated files only).
pub const DISK_LOGS: &str = "logs";

/// One slice of Pled Harness's footprint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskCategory {
    /// A [`DISK_CATEGORY_IDS`] entry.
    pub id: String,
    pub label: String,
    /// The directory or file the category lives in, absolute.
    pub path: String,
    /// Allocated bytes (blocks on Unix, length elsewhere).
    pub bytes: u64,
    pub files: u64,
    /// Bytes of it a safe action can give back (the whole cache; rotated logs).
    #[serde(default)]
    pub reclaimable: u64,
    /// The walk stopped before the end of this category: `bytes` and `files` are lower bounds.
    #[serde(default)]
    pub partial: bool,
}

/// Everything Pled Harness keeps on disk, by part.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskUsage {
    pub categories: Vec<DiskCategory>,
    /// Some walk hit its entry, depth or time cap.
    #[serde(default)]
    pub partial: bool,
    /// Bytes free to this user on the filesystem holding `disk_path`.
    #[serde(default)]
    pub free_bytes: Option<u64>,
    /// Size of that filesystem.
    #[serde(default)]
    pub disk_bytes: Option<u64>,
    /// The data directory whose filesystem `free_bytes` and `disk_bytes` describe.
    #[serde(default)]
    pub disk_path: String,
    /// When the walk finished, Unix milliseconds.
    #[serde(default)]
    pub scanned_at_ms: u64,
    /// What the last action did, or why it did nothing ("a turn is running").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl DiskUsage {
    /// Bytes Pled Harness occupies, all categories together.
    pub fn total_bytes(&self) -> u64 {
        self.categories.iter().map(|c| c.bytes).sum()
    }

    /// Files Pled Harness occupies, all categories together.
    pub fn total_files(&self) -> u64 {
        self.categories.iter().map(|c| c.files).sum()
    }

    /// What `id` could give back; zero for an unknown category.
    pub fn reclaimable(&self, id: &str) -> u64 {
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map_or(0, |c| c.reclaimable)
    }
}

/// `812 B`, `1.5 KiB`, `3.2 GiB`: binary units, one decimal above a byte.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(id: &str, bytes: u64, files: u64, reclaimable: u64) -> DiskCategory {
        DiskCategory {
            id: id.into(),
            bytes,
            files,
            reclaimable,
            ..DiskCategory::default()
        }
    }

    #[test]
    fn totals_sum_the_categories_and_reclaimable_finds_by_id() {
        let usage = DiskUsage {
            categories: vec![cat(DISK_CACHE, 10, 2, 10), cat(DISK_LOGS, 5, 1, 3)],
            ..DiskUsage::default()
        };
        assert_eq!(usage.total_bytes(), 15);
        assert_eq!(usage.total_files(), 3);
        assert_eq!(usage.reclaimable(DISK_LOGS), 3);
        assert_eq!(usage.reclaimable("nope"), 0);
    }

    #[test]
    fn human_bytes_picks_the_unit() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MiB");
    }

    #[test]
    fn the_two_action_ids_are_listed() {
        assert!(DISK_CATEGORY_IDS.contains(&DISK_CACHE));
        assert!(DISK_CATEGORY_IDS.contains(&DISK_LOGS));
    }
}
