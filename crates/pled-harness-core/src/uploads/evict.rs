//! Keeping the upload store within its caps.

use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use super::{EvictReport, PARTIAL_DIR, UploadError, UploadStore};

impl UploadStore {
    /// Removes the least recently used files until the store (finished files and the bytes of
    /// uploads in flight together) is within its caps, drops expired and orphaned half-sent
    /// uploads and empty hash directories. Excludes finishing uploads while it runs, so two
    /// passes never both count the same files.
    pub fn evict(&self) -> Result<EvictReport, UploadError> {
        let _layout = self
            .shared
            .layout
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut report = EvictReport::default();
        let dirs = match fs::read_dir(&self.root) {
            Ok(dirs) => dirs,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(report),
            Err(error) => return Err(error.into()),
        };
        let partial_bytes = self.sweep_partials();
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        let mut hash_dirs: Vec<PathBuf> = Vec::new();
        for dir in dirs.flatten() {
            let path = dir.path();
            if dir.file_name() == PARTIAL_DIR || !path.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&path) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_file() {
                    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    files.push((mtime, meta.len(), entry.path()));
                }
            }
            hash_dirs.push(path);
        }
        files.sort();
        let kept: u64 = files.iter().map(|file| file.1).sum();
        report.kept_partial_bytes = partial_bytes;
        let mut total = kept + partial_bytes;
        let mut count = files.len();
        for (_, len, path) in files {
            if total <= self.max_bytes && count <= self.max_files {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
                count -= 1;
                report.removed_files += 1;
                report.removed_bytes += len;
            }
        }
        for dir in hash_dirs {
            // Fails (and is left) while the directory still holds a file.
            let _ = fs::remove_dir(dir);
        }
        report.kept_files = count;
        report.kept_bytes = total.saturating_sub(partial_bytes);
        Ok(report)
    }

    /// Drops the expired uploads, then every partial file that no upload in flight owns (left
    /// by a daemon that stopped mid-upload), whatever its file time says; the bytes the
    /// remaining ones hold.
    fn sweep_partials(&self) -> u64 {
        self.drop_expired();
        let Ok(entries) = fs::read_dir(self.partial_dir()) else {
            return 0;
        };
        // List first, ask the registry second: an upload registers before it creates its
        // file, so a file in this list is always known unless it is an orphan.
        let listed: Vec<(PathBuf, u64)> = entries
            .flatten()
            .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?.len())))
            .collect();
        let live = self.live_ids();
        let mut bytes = 0;
        for (path, len) in listed {
            let owned = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|id| live.contains(id));
            if owned {
                bytes += len;
            } else {
                let _ = fs::remove_file(&path);
            }
        }
        bytes
    }
}
