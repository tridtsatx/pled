//! The host's store of files remote clients upload so a message can attach them.
//!
//! * Layout: `<root>/<sha256>/<stem>.<ext>` — content-addressed, the file name derived from
//!   the sender's (`names::stored_name`: only `[A-Za-z0-9._-]`, safe in a shell and a file
//!   manager). The sender's own name travels beside it, cleaned, as the display name. A file
//!   in flight lives in `<root>/.partial/<upload id>.part` until its last piece has passed the
//!   hash check; two clients sending the same file each have their own partial.
//! * Owner: the daemon. `Core` holds the one store and writes it from `Request::UploadChunk`
//!   (a connection's pieces arrive through its [`UploadScope`]) and evicts at start and after
//!   every finished upload; the model's `read` only reads. There is no timer.
//! * Cap: [`MAX_UPLOAD_STORE_BYTES`] and [`MAX_UPLOAD_STORE_FILES`] over the whole store (the
//!   bytes of uploads in flight count), [`MAX_UPLOAD_BYTES`] per file. The least recently
//!   used files go first (mtime, bumped whenever a message attaches a file again). The
//!   in-flight limits are in `registry`: per daemon, per device, per idle time.
//! * Work: appending a piece and hashing it happen under that upload's own lock, and the
//!   hash is finished with the last piece — nothing reads a file back. Only the layout lock
//!   is shared: finishing uploads read-lock it, an eviction pass write-locks it.
//!   [`UploadStore::blocking`] bounds how many uploads do disk work at once.
//! * Invalidation: files are immutable (the directory is the hash of the content). A file
//!   evicted while history still references it makes `read` fail with a "no longer stored"
//!   error; the reference line in history stays as it was.

mod evict;
mod names;
mod registry;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

use pled_harness_types::{
    MAX_UPLOAD_BYTES, MAX_UPLOAD_STORE_BYTES, MAX_UPLOAD_STORE_FILES, UPLOAD_CHUNK_BYTES,
    UploadProgress,
};
use sha2::Digest;

pub use names::{display_name, stored_name};
use registry::Partial;
pub use registry::UploadScope;

#[cfg(test)]
#[path = "uploads_tests.rs"]
mod uploads_tests;

const PARTIAL_DIR: &str = ".partial";
/// Uploads that do disk work at the same time (each is a short append, but the last one also
/// moves the file and evicts).
const BLOCKING_WORKERS: usize = 4;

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
    #[error("the host holds {held} bytes of this upload, not {offset}: continue from {held}")]
    Offset { held: u64, offset: u64 },
    #[error(
        "the host does not know this upload (it expired, or its connection ended): send the file \
         again from the start"
    )]
    UnknownUpload,
    #[error("too many uploads are in progress; wait for one to finish")]
    TooManyInFlight,
    #[error("this device already has {limit} uploads in progress; wait for one to finish")]
    OwnerQuota { limit: usize },
    #[error("the host already holds a file under this hash with another size")]
    SizeMismatch,
    #[error("the received file hashes to {actual}, not the announced {expected}")]
    HashMismatch { expected: String, actual: String },
    #[error("upload task failed: {0}")]
    Task(String),
}

/// What an eviction pass removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvictReport {
    pub removed_files: usize,
    pub removed_bytes: u64,
    pub kept_files: usize,
    pub kept_bytes: u64,
    /// Bytes of uploads in flight, counted toward the cap with the kept files.
    pub kept_partial_bytes: u64,
}

/// One piece of an upload, as `Request::UploadChunk` carries it (already decoded).
#[derive(Clone, Copy, Debug)]
pub struct Chunk<'a> {
    pub sha256: &'a str,
    pub name: &'a str,
    pub size: u64,
    pub offset: u64,
    /// The id the host named the upload with; `None` on the first piece.
    pub upload: Option<&'a str>,
    pub data: &'a [u8],
}

/// State shared by every clone of a store.
#[derive(Debug)]
struct Shared {
    registry: Mutex<registry::Registry>,
    /// Finishing uploads (moving a file into place) read, an eviction pass writes.
    layout: RwLock<()>,
    /// Bounds the uploads doing disk work at once.
    io: tokio::sync::Semaphore,
}

#[derive(Clone, Debug)]
pub struct UploadStore {
    root: PathBuf,
    max_bytes: u64,
    max_files: usize,
    /// How long an upload may sit idle before the next one to start drops it.
    partial_ttl: Duration,
    shared: Arc<Shared>,
}

impl UploadStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            max_bytes: MAX_UPLOAD_STORE_BYTES,
            max_files: MAX_UPLOAD_STORE_FILES,
            partial_ttl: registry::PARTIAL_TTL,
            shared: Arc::new(Shared {
                registry: Mutex::new(registry::Registry::default()),
                layout: RwLock::new(()),
                io: tokio::sync::Semaphore::new(BLOCKING_WORKERS),
            }),
        }
    }

    /// The same store with other caps (tests; the daemon uses the protocol's).
    #[must_use]
    pub fn with_caps(mut self, max_bytes: u64, max_files: usize) -> Self {
        self.max_bytes = max_bytes;
        self.max_files = max_files;
        self
    }

    /// The same store with another idle limit for half-sent uploads (tests).
    #[must_use]
    pub fn with_partial_ttl(mut self, ttl: Duration) -> Self {
        self.partial_ttl = ttl;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn partial_dir(&self) -> PathBuf {
        self.root.join(PARTIAL_DIR)
    }

    /// Where the file uploaded as `hash` under `name` lives, when it is stored.
    pub fn path_of(&self, hash: &str, name: &str) -> Option<PathBuf> {
        let path = self.stored_path(hash, name)?;
        path.is_file().then_some(path)
    }

    fn stored_path(&self, hash: &str, name: &str) -> Option<PathBuf> {
        valid_hash(hash).then(|| self.root.join(hash).join(stored_name(name)))
    }

    /// Runs `work` (disk work for an upload) on the blocking pool, at most
    /// [`BLOCKING_WORKERS`] at a time: a flood of pieces queues here instead of taking every
    /// blocking thread the daemon has.
    pub async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, UploadError> {
        let _permit = self
            .shared
            .io
            .acquire()
            .await
            .map_err(|error| UploadError::Task(error.to_string()))?;
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|error| UploadError::Task(error.to_string()))
    }

    /// Takes one piece of an upload for `scope`. The first (`offset` 0, no id) starts an
    /// upload and the answer names it; later ones carry the id and must continue what is
    /// held; the last one is checked against `sha256` and moved into place (`done`). A file
    /// already stored under the hash answers `done` without a write.
    pub fn put_chunk(
        &self,
        scope: &UploadScope,
        chunk: Chunk<'_>,
    ) -> Result<UploadProgress, UploadError> {
        let end = check(&chunk)?;
        let stored = self
            .stored_path(chunk.sha256, chunk.name)
            .ok_or(UploadError::InvalidHash)?;
        {
            let _layout = self.shared.layout.read().unwrap_or_else(|e| e.into_inner());
            if let Ok(meta) = fs::metadata(&stored)
                && meta.is_file()
            {
                if meta.len() != chunk.size {
                    return Err(UploadError::SizeMismatch);
                }
                touch(&stored);
                if let Some(id) = chunk.upload {
                    // Another upload of the same file finished first: this one is not needed.
                    self.abandon_owned(scope, id);
                }
                return Ok(UploadProgress {
                    received: chunk.size,
                    done: true,
                    upload: None,
                });
            }
            if let Some(donor) = find_existing_blob(&self.root.join(chunk.sha256)) {
                let donor_meta = fs::metadata(&donor)?;
                if donor_meta.len() != chunk.size {
                    return Err(UploadError::SizeMismatch);
                }
                if let Some(parent) = stored.parent() {
                    fs::create_dir_all(parent)?;
                }
                match fs::hard_link(&donor, &stored) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && stored.is_file() => {
                    }
                    Err(_) => {
                        let tmp = self.partial_dir().join(format!(
                            "dedup-{}-{}.tmp",
                            std::process::id(),
                            pled_harness_types::SessionId::generate().as_str()
                        ));
                        fs::create_dir_all(self.partial_dir())?;
                        fs::copy(&donor, &tmp)?;
                        if let Err(err) = place(&tmp, &stored) {
                            let _ = fs::remove_file(&tmp);
                            return Err(err.into());
                        }
                    }
                }
                touch(&stored);
                if let Some(id) = chunk.upload {
                    self.abandon_owned(scope, id);
                }
                drop(_layout);
                let _ = self.evict();
                return Ok(UploadProgress {
                    received: chunk.size,
                    done: true,
                    upload: None,
                });
            }
        }

        let (id, state) = match chunk.upload {
            None if chunk.offset == 0 => self.begin(scope, &chunk)?,
            None => return Err(UploadError::UnknownUpload),
            Some(id) => (
                id.to_owned(),
                self.lookup(scope, id, chunk.sha256, chunk.size)?,
            ),
        };
        match append(&state, &chunk, end) {
            Ok(Appended::More) => Ok(UploadProgress {
                received: end,
                done: false,
                upload: Some(id),
            }),
            Ok(Appended::Last(actual)) => {
                self.finish(&id, &chunk, &actual, &stored)?;
                Ok(UploadProgress {
                    received: chunk.size,
                    done: true,
                    upload: None,
                })
            }
            // The piece did not continue what is held: the upload stays as it was.
            Err(error @ UploadError::Offset { .. }) => Err(error),
            Err(error) => {
                self.abandon(&id);
                Err(error)
            }
        }
    }

    /// Starts an upload: registered first (limits), its file created second.
    fn begin(
        &self,
        scope: &UploadScope,
        chunk: &Chunk<'_>,
    ) -> Result<(String, Arc<Mutex<Partial>>), UploadError> {
        let started = self.register(scope, chunk.sha256, chunk.size)?;
        let created =
            fs::create_dir_all(self.partial_dir()).and_then(|()| fs::File::create(&started.path));
        match created {
            Ok(file) => {
                started
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .file = Some(file);
                Ok((started.id, started.state))
            }
            Err(error) => {
                self.abandon(&started.id);
                Err(error.into())
            }
        }
    }

    /// The last piece is in: the partial file becomes the stored file when the hash matches,
    /// and is removed when it does not.
    fn finish(
        &self,
        id: &str,
        chunk: &Chunk<'_>,
        actual: &str,
        stored: &Path,
    ) -> Result<(), UploadError> {
        let partial = self.partial_dir().join(format!("{id}.part"));
        {
            // Held from the moment the upload leaves the registry until its file is in
            // place: an eviction pass (write lock) must not take it for an orphan.
            let _layout = self
                .shared
                .layout
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            self.forget(id);
            if actual != chunk.sha256 {
                let _ = fs::remove_file(&partial);
                return Err(UploadError::HashMismatch {
                    expected: chunk.sha256.to_owned(),
                    actual: actual.to_owned(),
                });
            }
            if let Err(error) = place(&partial, stored) {
                let _ = fs::remove_file(&partial);
                return Err(error.into());
            }
        }
        if let Err(error) = self.evict() {
            log::warn!("upload store eviction failed: {error}");
        }
        Ok(())
    }
}

/// What a piece did to its upload.
enum Appended {
    More,
    /// It was the last piece; the hash of everything received.
    Last(String),
}

fn find_existing_blob(hash_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(hash_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
        {
            return Some(path);
        }
    }
    None
}

/// Appends `chunk` to the upload under its own lock, hashing as it goes.
fn append(state: &Mutex<Partial>, chunk: &Chunk<'_>, end: u64) -> Result<Appended, UploadError> {
    let mut part = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if part.received != chunk.offset {
        return Err(UploadError::Offset {
            held: part.received,
            offset: chunk.offset,
        });
    }
    let Some(file) = part.file.as_mut() else {
        return Err(UploadError::UnknownUpload);
    };
    file.write_all(chunk.data)?;
    part.hasher.update(chunk.data);
    part.received = end;
    if end < chunk.size {
        return Ok(Appended::More);
    }
    // Closed before it is moved (Windows will not move an open file).
    drop(part.file.take());
    let hasher = std::mem::take(&mut part.hasher);
    Ok(Appended::Last(hex(&hasher.finalize())))
}

/// Moves the finished `partial` to `stored`. Another upload of the same file may have got
/// there first: its copy is the same bytes, so that is success too.
fn place(partial: &Path, stored: &Path) -> std::io::Result<()> {
    if stored.is_file() {
        let _ = fs::remove_file(partial);
        return Ok(());
    }
    if let Some(dir) = stored.parent() {
        fs::create_dir_all(dir)?;
    }
    match fs::rename(partial, stored) {
        Ok(()) => {
            mark_from_internet(stored);
            Ok(())
        }
        Err(_) if stored.is_file() => {
            let _ = fs::remove_file(partial);
            Ok(())
        }
        Err(error) => Err(error),
    }
}

/// Windows: the copy came from another computer, so it gets the "downloaded from the
/// internet" mark (zone 3) that makes Explorer and Office warn before opening it. Best
/// effort: a volume without alternate data streams just goes without.
#[cfg(windows)]
fn mark_from_internet(path: &Path) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    if let Err(error) = fs::write(&stream, "[ZoneTransfer]\r\nZoneId=3\r\n") {
        log::warn!(
            "could not mark the uploaded file {} as downloaded: {error}",
            path.display()
        );
    }
}

#[cfg(not(windows))]
fn mark_from_internet(_path: &Path) {}

/// The limits of one piece; where it ends.
fn check(chunk: &Chunk<'_>) -> Result<u64, UploadError> {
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
    chunk
        .offset
        .checked_add(chunk.data.len() as u64)
        .filter(|end| *end <= chunk.size)
        .ok_or(UploadError::OutOfRange {
            len: chunk.data.len(),
            offset: chunk.offset,
            size: chunk.size,
        })
}

/// Marks `path` as used just now, so eviction takes older files first.
pub fn touch(path: &Path) {
    if let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
