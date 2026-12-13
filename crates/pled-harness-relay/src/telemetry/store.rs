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
/// Reports older than this (by their `received` time) are dropped.
pub const RETENTION_SECS: u64 = 180 * 24 * 3600;

const SHARDS: usize = 64;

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
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            locks: (0..SHARDS).map(|_| Mutex::new(())).collect(),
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
        let mut loaded = self.load(id).await?;
        loaded.lines.push(Line {
            received: now,
            text,
        });
        let trimmed = trim(&mut loaded.lines, now);
        if trimmed || loaded.dirty {
            return self.write(id, &loaded.lines).await;
        }
        let last = &loaded.lines[loaded.lines.len() - 1];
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

    /// The stored reports, oldest first; expired ones are pruned from the file on the way.
    pub async fn list(&self, id: &str, now: u64) -> io::Result<Vec<Stored>> {
        let _guard = self.lock(id).await;
        let mut loaded = self.load(id).await?;
        if trim(&mut loaded.lines, now) || loaded.dirty {
            self.write(id, &loaded.lines).await?;
        }
        Ok(loaded
            .lines
            .iter()
            .filter_map(|l| serde_json::from_str(&l.text).ok())
            .collect())
    }

    pub async fn delete(&self, id: &str) -> io::Result<()> {
        let _guard = self.lock(id).await;
        self.write(id, &[]).await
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
