//! Report storage: one JSONL file per id, `<dir>/<id>.jsonl`, each line
//! `{"received": <unix secs>, "report": {...}}`. Appends go through a per-id lock (sharded);
//! pruning and capping rewrite the file through a temp file and a rename, so a reader never
//! sees half a file. File names come only from [`valid_id`], never from the request.

use std::io;
use std::path::PathBuf;

use pled_harness_telemetry_wire::{Report, valid_id};

use crate::product::Product;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, MutexGuard};

/// Reports kept per id; the oldest are dropped first.
pub const MAX_REPORTS: usize = 500;
/// File size kept per id (a line counts with its newline); the oldest lines are dropped first.
pub const MAX_FILE_BYTES: usize = 2 << 20;
/// Global cap on stored telemetry files across all ids.
pub const MAX_TOTAL_FILES: usize = 4096;
/// Global cap on total stored telemetry bytes across all ids.
pub const MAX_TOTAL_BYTES: u64 = 512 << 20;
/// Reports older than this (by their `received` time) are dropped.
pub const RETENTION_SECS: u64 = 180 * 24 * 3600;

const SHARDS: usize = 64;

#[derive(Clone, Copy, Debug, Default)]
struct Usage {
    files: usize,
    bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stored {
    pub received: u64,
    /// The edition that sent it (its `User-Agent`); lines stored before this field are the harness's.
    #[serde(default)]
    pub product: Product,
    pub report: Report,
}

/// One stored line, parsed only as far as pruning needs.
struct Line {
    received: u64,
    text: String,
}

/// The lines of a file plus whether it needs a rewrite before the next append (an unreadable
/// line was skipped, or the last line lacks its newline after a crash).
struct Loaded {
    lines: Vec<Line>,
    dirty: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub files: usize,
    pub lines_dropped: usize,
    pub files_removed: usize,
}

pub struct Store {
    dir: PathBuf,
    locks: Vec<Mutex<()>>,
    max_total_files: usize,
    max_total_bytes: u64,
    usage: Mutex<Option<Usage>>,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self::with_caps(dir, MAX_TOTAL_FILES, MAX_TOTAL_BYTES)
    }

    pub(crate) fn with_caps(dir: PathBuf, max_total_files: usize, max_total_bytes: u64) -> Self {
        Self {
            dir,
            locks: (0..SHARDS).map(|_| Mutex::new(())).collect(),
            max_total_files,
            max_total_bytes,
            usage: Mutex::new(None),
        }
    }

    async fn scan_usage(&self) -> io::Result<Usage> {
        let mut usage = Usage::default();
        let mut rd = match tokio::fs::read_dir(&self.dir).await {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(usage),
            Err(e) => return Err(e),
        };
        while let Some(e) = rd.next_entry().await? {
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.strip_suffix(".jsonl").is_some_and(valid_id)
                && let Ok(meta) = tokio::fs::symlink_metadata(e.path()).await
                && meta.is_file()
            {
                usage.files += 1;
                usage.bytes = usage.bytes.saturating_add(meta.len());
            }
        }
        Ok(usage)
    }

    async fn reserve_usage(&self, old_bytes: Option<u64>, new_bytes: u64) -> io::Result<Usage> {
        let mut guard = self.usage.lock().await;
        let current = match *guard {
            Some(usage) => usage,
            None => self.scan_usage().await?,
        };
        let next_files = if old_bytes.is_some() {
            current.files
        } else {
            current.files.saturating_add(1)
        };
        let next_bytes = current
            .bytes
            .saturating_sub(old_bytes.unwrap_or(0))
            .saturating_add(new_bytes);
        if (old_bytes.is_none() && next_files > self.max_total_files)
            || next_bytes > self.max_total_bytes
        {
            *guard = Some(current);
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "telemetry store capacity exceeded",
            ));
        }
        let next = Usage {
            files: next_files,
            bytes: next_bytes,
        };
        *guard = Some(next);
        Ok(next)
    }

    async fn release_usage(&self, old_bytes: Option<u64>, new_bytes: Option<u64>) {
        let mut guard = self.usage.lock().await;
        if let Some(usage) = guard.as_mut() {
            if let Some(old) = old_bytes {
                usage.bytes = usage.bytes.saturating_sub(old);
                if new_bytes.is_none() {
                    usage.files = usage.files.saturating_sub(1);
                }
            } else if new_bytes.is_some() {
                usage.files = usage.files.saturating_add(1);
            }
            if let Some(new) = new_bytes {
                usage.bytes = usage.bytes.saturating_add(new);
            }
        }
    }

    fn path(&self, id: &str) -> PathBuf {
        debug_assert!(valid_id(id));
        self.dir.join(format!("{id}.jsonl"))
    }

    fn tmp_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.jsonl.tmp"))
    }

    async fn lock(&self, id: &str) -> MutexGuard<'_, ()> {
        // `id` is validated hex (wider than a u64); its first 16 digits pick a stable shard.
        let shard = id
            .get(..16)
            .and_then(|head| u64::from_str_radix(head, 16).ok())
            .unwrap_or(0) as usize
            % SHARDS;
        self.locks[shard].lock().await
    }

    async fn load(&self, id: &str) -> io::Result<Loaded> {
        let bytes = match tokio::fs::read(self.path(id)).await {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Loaded {
                    lines: Vec::new(),
                    dirty: false,
                });
            }
            Err(e) => return Err(e),
        };
        #[derive(Deserialize)]
        struct Head {
            received: u64,
        }
        let mut dirty = bytes.last().is_some_and(|b| *b != b'\n');
        let mut lines = Vec::new();
        for raw in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let parsed = std::str::from_utf8(raw)
                .ok()
                .and_then(|t| Some((serde_json::from_str::<Head>(t).ok()?.received, t)));
            match parsed {
                Some((received, text)) => lines.push(Line {
                    received,
                    text: text.to_owned(),
                }),
                None => dirty = true,
            }
        }
        Ok(Loaded { lines, dirty })
    }

    /// Replaces the file with `lines` (temp file + rename), or removes it when there are none.
    async fn write(&self, id: &str, lines: &[Line]) -> io::Result<()> {
        if lines.is_empty() {
            return match tokio::fs::remove_file(self.path(id)).await {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let mut buf = String::with_capacity(lines.iter().map(|l| l.text.len() + 1).sum());
        for l in lines {
            buf.push_str(&l.text);
            buf.push('\n');
        }
        let tmp = self.tmp_path(id);
        tokio::fs::write(&tmp, buf).await?;
        tokio::fs::rename(&tmp, self.path(id)).await
    }

    /// Appends one report received at `now`; drops expired and over-cap lines.
    pub async fn append(
        &self,
        id: &str,
        now: u64,
        product: Product,
        report: &Report,
    ) -> io::Result<()> {
        let text = serde_json::to_string(&Stored {
            received: now,
            product,
            report: report.clone(),
        })
        .map_err(io::Error::other)?;
        let _guard = self.lock(id).await;
        tokio::fs::create_dir_all(&self.dir).await?;
        let old_bytes = match tokio::fs::symlink_metadata(self.path(id)).await {
            Ok(meta) if meta.is_file() => Some(meta.len()),
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "telemetry target is not a regular file",
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let mut loaded = self.load(id).await?;
        loaded.lines.push(Line {
            received: now,
            text,
        });
        let trimmed = trim(&mut loaded.lines, now);
        let new_bytes: u64 = loaded.lines.iter().map(|l| (l.text.len() + 1) as u64).sum();
        self.reserve_usage(old_bytes, new_bytes).await?;
        let result = if trimmed || loaded.dirty {
            self.write(id, &loaded.lines).await
        } else {
            let last = &loaded.lines[loaded.lines.len() - 1];
            async {
                let mut f = tokio::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.path(id))
                    .await?;
                f.write_all(format!("{}\n", last.text).as_bytes()).await?;
                // A tokio file hands the write to a blocking task: without the flush the reply
                // (and a `list` right after it) can run before the line reached the file.
                f.flush().await
            }
            .await
        };
        if result.is_err() {
            *self.usage.lock().await = None;
        }
        result
    }

    /// The stored reports, oldest first; expired ones are pruned from the file on the way.
    pub async fn list(&self, id: &str, now: u64) -> io::Result<Vec<Stored>> {
        let _guard = self.lock(id).await;
        let old_bytes = tokio::fs::symlink_metadata(self.path(id))
            .await
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len());
        let mut loaded = self.load(id).await?;
        if trim(&mut loaded.lines, now) || loaded.dirty {
            let new_bytes = if loaded.lines.is_empty() {
                None
            } else {
                Some(loaded.lines.iter().map(|l| (l.text.len() + 1) as u64).sum())
            };
            self.write(id, &loaded.lines).await?;
            self.release_usage(old_bytes, new_bytes).await;
        }
        Ok(loaded
            .lines
            .iter()
            .filter_map(|l| serde_json::from_str(&l.text).ok())
            .collect())
    }

    pub async fn delete(&self, id: &str) -> io::Result<()> {
        let _guard = self.lock(id).await;
        let old_bytes = tokio::fs::symlink_metadata(self.path(id))
            .await
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len());
        self.write(id, &[]).await?;
        if old_bytes.is_some() {
            self.release_usage(old_bytes, None).await;
        }
        Ok(())
    }

    /// Prunes every file in the directory and removes leftovers of an interrupted rewrite.
    pub async fn sweep(&self, now: u64) -> io::Result<Swept> {
        let mut out = Swept::default();
        let mut rd = match tokio::fs::read_dir(&self.dir).await {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e),
        };
        let mut ids = Vec::new();
        while let Some(e) = rd.next_entry().await? {
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if let Some(id) = name.strip_suffix(".jsonl").filter(|id| valid_id(id)) {
                ids.push(id.to_owned());
            } else if let Some(id) = name.strip_suffix(".jsonl.tmp").filter(|id| valid_id(id)) {
                let _guard = self.lock(id).await;
                let _ = tokio::fs::remove_file(self.tmp_path(id)).await;
            }
        }
        for id in ids {
            let _guard = self.lock(&id).await;
            let mut loaded = self.load(&id).await?;
            let before = loaded.lines.len();
            if trim(&mut loaded.lines, now) || loaded.dirty {
                self.write(&id, &loaded.lines).await?;
            }
            out.files += 1;
            out.lines_dropped += before - loaded.lines.len();
            out.files_removed += usize::from(loaded.lines.is_empty());
        }
        *self.usage.lock().await = None;
        Ok(out)
    }
}

/// Drops expired lines, then the oldest ones until the count and size caps hold (lines are in
/// arrival order). True when anything was dropped.
fn trim(lines: &mut Vec<Line>, now: u64) -> bool {
    let before = lines.len();
    lines.retain(|l| l.received.saturating_add(RETENTION_SECS) >= now);
    let mut drop = lines.len().saturating_sub(MAX_REPORTS);
    let mut bytes: usize = lines.iter().skip(drop).map(|l| l.text.len() + 1).sum();
    for l in lines.iter().skip(drop) {
        if bytes <= MAX_FILE_BYTES {
            break;
        }
        bytes -= l.text.len() + 1;
        drop += 1;
    }
    // Never drop the newest line (the one just appended), even if it alone exceeds the cap.
    drop = drop.min(lines.len().saturating_sub(1));
    lines.drain(..drop);
    lines.len() != before
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;
