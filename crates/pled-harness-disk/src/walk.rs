//! The capped walk: no symlink is followed, nothing outlives the call.

use std::fs::Metadata;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::Limits;

/// How often the clock is read: every this many entries (and on the first).
const CLOCK_EVERY: usize = 64;

/// The caps of one scan, spent across all its walks.
pub(crate) struct Budget {
    entries_left: usize,
    deadline: Instant,
    max_depth: usize,
    spent: usize,
    exhausted: bool,
}

impl Budget {
    pub(crate) fn new(limits: &Limits) -> Self {
        Self {
            entries_left: limits.max_entries,
            deadline: Instant::now() + limits.budget,
            max_depth: limits.max_depth,
            spent: 0,
            exhausted: false,
        }
    }

    /// The entry or time cap was hit: no walk starts or goes on.
    pub(crate) fn exhausted(&self) -> bool {
        self.exhausted
    }

    /// One more entry may be looked at.
    fn spend(&mut self) -> bool {
        if self.exhausted {
            return false;
        }
        let over_clock = self.spent.is_multiple_of(CLOCK_EVERY) && Instant::now() >= self.deadline;
        if self.entries_left == 0 || over_clock {
            self.exhausted = true;
            return false;
        }
        self.entries_left -= 1;
        self.spent += 1;
        true
    }
}

/// What one walk found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    pub bytes: u64,
    pub files: u64,
    pub partial: bool,
}

/// Allocated bytes where the platform says (blocks of 512 on Unix, so sparse files and
/// block rounding show as `du` shows them), else the length.
fn allocated(meta: &Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.blocks().saturating_mul(512)
    }
    #[cfg(not(unix))]
    {
        meta.len()
    }
}

/// Allocated bytes of one directory entry. NTFS rounds to clusters, so `du`-style
/// numbers there are the file's allocation size from `FILE_STANDARD_INFO`, which
/// `Metadata::len` does not give (it is the end of file).
fn entry_bytes(path: &Path, meta: &Metadata) -> u64 {
    #[cfg(windows)]
    if let Some(bytes) = crate::allocated::allocation_size(path) {
        return bytes;
    }
    let _ = path;
    allocated(meta)
}

/// Whether a directory entry is a reparse point (a symlink, a junction, or a
/// cloud/OneDrive placeholder) that must be counted as itself and never entered:
/// following one could leave the tree or loop forever.
fn is_reparse(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & crate::allocated::FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Sum the subtree under `root` (a file, a symlink, or a directory). A missing root is
/// empty, not partial; a root or directory that cannot be read makes the tally partial.
/// A symlink counts as one file of its own size and is never entered.
pub(crate) fn walk(root: &Path, budget: &mut Budget) -> Tally {
    let mut tally = Tally::default();
    let meta = match std::fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(error) => {
            tally.partial = error.kind() != ErrorKind::NotFound;
            return tally;
        }
    };
    // A reparse point (symlink, junction, cloud placeholder) is never entered: its
    // metadata already reports the link itself, and following it could leave the
    // tree or loop.
    if !meta.is_dir() || is_reparse(&meta) {
        tally.bytes = entry_bytes(root, &meta);
        tally.files = 1;
        return tally;
    }
    tally.bytes = entry_bytes(root, &meta);
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                tally.partial |= error.kind() != ErrorKind::NotFound;
                continue;
            }
        };
        for entry in entries {
            if !budget.spend() {
                tally.partial = true;
                return tally;
            }
            let Ok(entry) = entry else {
                tally.partial = true;
                continue;
            };
            // `DirEntry::metadata` is an lstat: a symlink reports itself.
            let meta = match entry.metadata() {
                Ok(meta) => meta,
                Err(error) => {
                    tally.partial |= error.kind() != ErrorKind::NotFound;
                    continue;
                }
            };
            tally.bytes = tally
                .bytes
                .saturating_add(entry_bytes(&entry.path(), &meta));
            // A reparse point counts as itself: entering a junction or a cloud
            // placeholder could leave the tree, loop, or download a whole drive.
            if !meta.is_dir() || is_reparse(&meta) {
                tally.files += 1;
            } else if depth < budget.max_depth {
                stack.push((entry.path(), depth + 1));
            } else {
                tally.partial = true;
            }
        }
    }
    tally
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod walk_tests;
