//! The host's store of files remote clients upload so a message can attach them.
//!
//! * Layout: `<root>/<sha256>/<name>` — content-addressed, with the file's own (cleaned) name
//!   kept so the model sees it in the path it reads. A file in flight lives in
//!   `<root>/.partial/<sha256>.part` until its last piece has passed the hash check.
//! * Owner: the daemon. `Core` writes it from `Request::UploadChunk` and evicts at start and
//!   after every finished upload; the model's `read` only reads. There is no timer.
//! * Cap: [`MAX_UPLOAD_STORE_BYTES`] and [`MAX_UPLOAD_STORE_FILES`] over the whole store,
//!   [`MAX_UPLOAD_BYTES`] per file. The least recently used files go first (mtime, bumped
//!   whenever a message attaches a file again). At most [`MAX_PARTIALS`] uploads are in
//!   flight, and one idle for [`PARTIAL_TTL`] is dropped when the next upload starts.
//! * Invalidation: files are immutable (the directory is the hash of the content). A file
//!   evicted while history still references it makes `read` fail with a "no longer stored"
//!   error; the reference line in history stays as it was.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use pled_harness_types::{
    MAX_UPLOAD_BYTES, MAX_UPLOAD_STORE_BYTES, MAX_UPLOAD_STORE_FILES, UPLOAD_CHUNK_BYTES,
    UPLOAD_NAME_MAX_BYTES, UploadProgress,
};
use sha2::{Digest, Sha256};

#[cfg(test)]
#[path = "uploads_tests.rs"]
mod uploads_tests;

const PARTIAL_DIR: &str = ".partial";
/// Uploads in flight at once; each is at most [`MAX_UPLOAD_BYTES`] on disk.
const MAX_PARTIALS: usize = 8;
/// How long a half-sent upload is kept.
const PARTIAL_TTL: Duration = Duration::from_secs(60 * 60);
/// Read granularity when hashing a stored file.
const HASH_BLOCK: usize = 64 * 1024;

/// One writer at a time: a chunk is a short append, and the last one a hash pass, so a single
/// lock is enough for the few uploads a daemon sees.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("upload store io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("the upload hash must be 64 lowercase hex characters")]
    InvalidHash,
    #[error("the file is {size} bytes, over the {limit} byte upload limit")]
    TooLarge { size: u64, limit: u64 },
    #[error("a chunk of {len} bytes at offset {offset} does not fit a file of {size} bytes")]
    OutOfRange { len: usize, offset: u64, size: u64 },
    #[error("a chunk is at most {limit} bytes, this one is {len}")]
    ChunkTooLarge { len: usize, limit: usize },
    #[error("the host holds {held} bytes of this upload, not {offset}: send it again from 0")]
    Offset { held: u64, offset: u64 },
    #[error("too many uploads are in progress; wait for one to finish")]
    TooManyInFlight,
    #[error("the host already holds a file under this hash with another size")]
    SizeMismatch,
    #[error("the received file hashes to {actual}, not the announced {expected}")]
    HashMismatch { expected: String, actual: String },
}

/// What an eviction pass removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvictReport {
    pub removed_files: usize,
    pub removed_bytes: u64,
    pub kept_files: usize,
    pub kept_bytes: u64,
}

/// One piece of an upload, as `Request::UploadChunk` carries it (already decoded).
#[derive(Clone, Copy, Debug)]
pub struct Chunk<'a> {
    pub sha256: &'a str,
    pub name: &'a str,
    pub size: u64,
    pub offset: u64,
    pub data: &'a [u8],
}

#[derive(Clone, Debug)]
pub struct UploadStore {
    root: PathBuf,
    max_bytes: u64,
    max_files: usize,
}

impl UploadStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            max_bytes: MAX_UPLOAD_STORE_BYTES,
            max_files: MAX_UPLOAD_STORE_FILES,
        }
    }

    /// The same store with other caps (tests; the daemon uses the protocol's).
    #[must_use]
    pub fn with_caps(mut self, max_bytes: u64, max_files: usize) -> Self {
        self.max_bytes = max_bytes;
        self.max_files = max_files;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the file uploaded as `hash` under `name` lives, when it is stored.
    pub fn path_of(&self, hash: &str, name: &str) -> Option<PathBuf> {
        if !valid_hash(hash) {
            return None;
        }
        let path = self.root.join(hash).join(clean_name(name));
        path.is_file().then_some(path)
    }

    /// Takes one piece of an upload. The first (`offset` 0) starts it over, later ones must
    /// continue what is held; the last one is checked against `sha256` and moved into place
    /// (`done`). A file already stored under the hash answers `done` without a write.
    pub fn put_chunk(&self, chunk: Chunk<'_>) -> Result<UploadProgress, UploadError> {
        if !valid_hash(chunk.sha256) {
            return Err(UploadError::InvalidHash);
        }
        if chunk.size > MAX_UPLOAD_BYTES {
            return Err(UploadError::TooLarge {
                size: chunk.size,
                limit: MAX_UPLOAD_BYTES,
            });
        }
        if chunk.data.len() > UPLOAD_CHUNK_BYTES {
            return Err(UploadError::ChunkTooLarge {
                len: chunk.data.len(),
                limit: UPLOAD_CHUNK_BYTES,
            });
        }
        let end = chunk
            .offset
            .checked_add(chunk.data.len() as u64)
            .filter(|end| *end <= chunk.size)
            .ok_or(UploadError::OutOfRange {
                len: chunk.data.len(),
                offset: chunk.offset,
                size: chunk.size,
            })?;

        let _guard = WRITE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let stored = self.root.join(chunk.sha256).join(clean_name(chunk.name));
        if let Ok(meta) = fs::metadata(&stored)
            && meta.is_file()
        {
            if meta.len() != chunk.size {
                return Err(UploadError::SizeMismatch);
            }
            touch(&stored);
            return Ok(UploadProgress {
                received: chunk.size,
                done: true,
            });
        }

        let partial_dir = self.root.join(PARTIAL_DIR);
        let partial = partial_dir.join(format!("{}.part", chunk.sha256));
        fs::create_dir_all(&partial_dir)?;
        if chunk.offset == 0 {
            drop_stale_partials(&partial_dir);
            if !partial.exists() && count_partials(&partial_dir) >= MAX_PARTIALS {
                return Err(UploadError::TooManyInFlight);
            }
            let mut file = fs::File::create(&partial)?;
            file.write_all(chunk.data)?;
        } else {
            let held = fs::metadata(&partial).map_or(0, |meta| meta.len());
            if held != chunk.offset {
                return Err(UploadError::Offset {
                    held,
                    offset: chunk.offset,
                });
            }
            let mut file = fs::OpenOptions::new().append(true).open(&partial)?;
            file.write_all(chunk.data)?;
        }
        if end < chunk.size {
            return Ok(UploadProgress {
                received: end,
                done: false,
            });
        }

        let actual = hash_file(&partial)?;
        if actual != chunk.sha256 {
            let _ = fs::remove_file(&partial);
            return Err(UploadError::HashMismatch {
                expected: chunk.sha256.to_owned(),
                actual,
            });
        }
        if let Some(dir) = stored.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::rename(&partial, &stored)?;
        if let Err(error) = self.evict_locked() {
            log::warn!("upload store eviction failed: {error}");
        }
        Ok(UploadProgress {
            received: chunk.size,
            done: true,
        })
    }

    /// Removes the least recently used files until the store is within its caps, drops
    /// stale half-sent uploads and empty hash directories.
    pub fn evict(&self) -> Result<EvictReport, UploadError> {
        let _guard = WRITE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.evict_locked()
    }

    fn evict_locked(&self) -> Result<EvictReport, UploadError> {
        let mut report = EvictReport::default();
        let dirs = match fs::read_dir(&self.root) {
            Ok(dirs) => dirs,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(report),
            Err(error) => return Err(error.into()),
        };
        drop_stale_partials(&self.root.join(PARTIAL_DIR));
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
        let mut total: u64 = files.iter().map(|file| file.1).sum();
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
        report.kept_bytes = total;
        Ok(report)
    }
}

/// Marks `path` as used just now, so eviction takes older files first.
pub fn touch(path: &Path) {
    if let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// `raw` as a file name that is safe to create: its last path component, with control
/// characters and the characters Windows refuses replaced, no trailing dots or spaces, at
/// most [`UPLOAD_NAME_MAX_BYTES`] bytes. `file` when nothing is left.
pub fn clean_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut name: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    name = name.trim().trim_end_matches(['.', ' ']).to_owned();
    while name.len() > UPLOAD_NAME_MAX_BYTES {
        name.pop();
    }
    if name.is_empty() || name.chars().all(|c| c == '.') {
        return "file".to_owned();
    }
    name
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Lowercase hex SHA-256 of the file, read in blocks.
fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut block = vec![0u8; HASH_BLOCK];
    loop {
        let read = file.read(&mut block)?;
        if read == 0 {
            break;
        }
        hasher.update(&block[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn count_partials(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, |entries| entries.flatten().count())
}

/// Removes half-sent uploads nobody touched for [`PARTIAL_TTL`].
fn drop_stale_partials(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let idle = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok());
        if idle.is_some_and(|idle| idle > PARTIAL_TTL) {
            let _ = fs::remove_file(entry.path());
        }
    }
}
