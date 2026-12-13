//! The reference model catalog: what models.dev (through catalog.stencil.so,
//! the same zstd blob oh-my-pi reads) knows about a model — its name, window,
//! output cap, reasoning dial, input modalities, kind, intelligence score and
//! speed — for the providers whose `/models` says little or nothing (a custom
//! gateway lists bare ids).
//!
//! Lifecycle, owned by the [`crate::ProviderRegistry`]:
//!
//! - Nothing happens until the daemon [`enable`](ReferenceCatalog::enable)s it
//!   with a cache path; tests and embedders never touch the network.
//! - The first [`ensure`](ReferenceCatalog::ensure) reads the disk copy (the
//!   blob as fetched, ~200 KB). A copy older than the TTL, or none, starts one
//!   background fetch; the stale copy keeps serving meanwhile. A failed fetch
//!   is not retried automatically for [`RETRY_AFTER`], so an offline machine
//!   does not hammer the network on every picker open.
//! - [`refresh`](ReferenceCatalog::refresh) (the picker's refresh key) fetches
//!   now, deduped against a fetch in flight.
//!
//! No timer runs: staleness is checked when the catalog is asked for. Nothing
//! here is on a turn's path — only `ListModels` / `RefreshModels` and the
//! daemon's start-up warm-up call in. The parsed index (~2.5k entries, well
//! under a megabyte) is replaced whole on a successful fetch and capped by
//! [`index::MAX_ENTRIES`]; the payload itself is capped before and after
//! decompression.

pub mod enrich;
pub mod identity;
pub mod index;
pub mod metrics;
pub mod plan;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::{Notify, OnceCell};

pub use index::{RefModel, ReferenceIndex};

pub const CATALOG_URL: &str = "https://catalog.stencil.so/models.json.zstd";
/// After a failed fetch, the next automatic attempt waits this long.
pub const RETRY_AFTER: Duration = Duration::from_secs(15 * 60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The blob as served (~200 KB today) and the JSON inside it (~3 MB).
const MAX_BLOB_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_JSON_BYTES: usize = 64 * 1024 * 1024;
/// Little-endian magic opening every zstd frame (RFC 8878).
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

#[derive(Debug, thiserror::Error)]
pub enum ReferenceError {
    #[error("reference catalog request failed: {0}")]
    Transport(String),
    #[error("reference catalog answered HTTP {0}")]
    Status(u16),
    #[error("reference catalog is larger than {0} bytes")]
    TooLarge(usize),
    #[error("reference catalog does not decompress: {0}")]
    Decode(String),
    #[error("reference catalog does not parse: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("reference catalog cache: {0}")]
    Io(#[from] std::io::Error),
    #[error("reference catalog proxy: {0}")]
    Proxy(String),
}

/// Where the catalog comes from and where its copy lives.
struct Source {
    url: String,
    path: PathBuf,
    ttl: Duration,
    client: reqwest::Client,
}

impl std::fmt::Debug for ReferenceCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReferenceCatalog").finish_non_exhaustive()
    }
}

#[derive(Default)]
pub struct ReferenceCatalog {
    source: RwLock<Option<Arc<Source>>>,
    /// The disk copy is read once, by whichever caller gets there first;
    /// concurrent callers wait for that read instead of racing past it.
    disk_read: OnceCell<()>,
    state: Mutex<State>,
    load_finished: Notify,
}

#[derive(Default)]
struct State {
    index: Option<Arc<ReferenceIndex>>,
    /// When the copy in memory was fetched: the disk file's mtime once loaded
    /// from there.
    fetched_at: Option<SystemTime>,
    last_attempt: Option<Instant>,
    in_flight: Option<Arc<Notify>>,
}

impl ReferenceCatalog {
    /// Fetch from `url` (normally [`CATALOG_URL`]), keep the copy at `path`,
    /// refetch once it is older than `ttl`, through `proxy` (the global
    /// `[provider] proxy`; `None` inherits the environment's).
    pub fn enable(
        &self,
        url: &str,
        path: PathBuf,
        ttl: Duration,
        proxy: Option<&str>,
    ) -> Result<(), ReferenceError> {
        let setting = pled_harness_net::ProxySetting::resolve(None, proxy)
            .map_err(|err| ReferenceError::Proxy(err.to_string()))?;
        let client = pled_harness_net::client_builder(&setting)
            .map_err(|err| ReferenceError::Proxy(err.to_string()))?
            .connect_timeout(CONNECT_TIMEOUT)
            .user_agent(format!("pled/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|err| ReferenceError::Transport(err.to_string()))?;
        *self.source.write().unwrap_or_else(|p| p.into_inner()) = Some(Arc::new(Source {
            url: url.to_string(),
            path,
            ttl,
            client,
        }));
        Ok(())
    }

    /// The index in memory, if any. Never waits, never fetches.
    pub fn snapshot(&self) -> Option<Arc<ReferenceIndex>> {
        self.lock().index.clone()
    }

    /// A disk read or fetch ended. One pending wake for the daemon, independent
    /// of the waiters on any particular fetch.
    pub async fn load_finished(&self) {
        self.load_finished.notified().await;
    }

    /// The `Notify` a fetch in flight trips when it ends; `None` when idle.
    pub fn in_flight(&self) -> Option<Arc<Notify>> {
        self.lock().in_flight.clone()
    }

    /// Load the disk copy if that has not happened yet, and start a background
    /// fetch when the copy is missing or older than the TTL. Returns once the
    /// disk copy is in memory; the fetch runs on.
    pub async fn ensure(self: &Arc<Self>) {
        let Some(source) = self.source() else {
            return;
        };
        self.disk_read
            .get_or_init(|| async {
                let path = source.path.clone();
                match tokio::task::spawn_blocking(move || load_disk(&path)).await {
                    Ok(Ok(Some((index, mtime)))) => {
                        let mut state = self.lock();
                        if state.index.is_none() {
                            state.index = Some(Arc::new(index));
                            state.fetched_at = Some(mtime);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(err)) => log::warn!("{err}; refetching it"),
                    Err(err) => log::warn!("reading the reference catalog failed: {err}"),
                }
                self.load_finished.notify_one();
            })
            .await;
        let start = {
            let mut state = self.lock();
            let stale = state
                .fetched_at
                .is_none_or(|at| at.elapsed().is_ok_and(|age| age > source.ttl));
            let backing_off = state
                .last_attempt
                .is_some_and(|at| at.elapsed() < RETRY_AFTER);
            let start = stale && !backing_off && state.in_flight.is_none();
            if start {
                state.in_flight = Some(Arc::new(Notify::new()));
                state.last_attempt = Some(Instant::now());
            }
            start
        };
        if start {
            let this = Arc::clone(self);
            tokio::spawn(async move {
                this.run_fetch(&source).await;
            });
        }
    }

    /// Fetch now, whatever the copy's age; joins a fetch already in flight.
    pub async fn refresh(&self) {
        let Some(source) = self.source() else {
            return;
        };
        let wait = {
            let mut state = self.lock();
            match &state.in_flight {
                // Snapshotted under the lock, before the runner can clear the
                // entry and notify, so the wake-up cannot be missed.
                Some(notify) => Some(Arc::clone(notify).notified_owned()),
                None => {
                    state.in_flight = Some(Arc::new(Notify::new()));
                    state.last_attempt = Some(Instant::now());
                    None
                }
            }
        };
        match wait {
            Some(notified) => notified.await,
            None => self.run_fetch(&source).await,
        }
    }

    /// One fetch, its `in_flight` entry cleared and its waiters woken at the
    /// end whatever happens (the guard runs on cancellation too).
    async fn run_fetch(&self, source: &Source) {
        struct Done<'a>(&'a ReferenceCatalog);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                if let Some(notify) = self.0.lock().in_flight.take() {
                    notify.notify_waiters();
                }
                self.0.load_finished.notify_one();
            }
        }
        let _done = Done(self);
        match fetch(source).await {
            Ok(index) => {
                let mut state = self.lock();
                state.index = Some(Arc::new(index));
                state.fetched_at = Some(SystemTime::now());
            }
            Err(err) => log::warn!("{err}"),
        }
    }

    fn source(&self) -> Option<Arc<Source>> {
        self.source
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// GET the blob, parse it, and keep it on disk for the next start.
async fn fetch(source: &Source) -> Result<ReferenceIndex, ReferenceError> {
    let blob = tokio::time::timeout(FETCH_TIMEOUT, download(source))
        .await
        .map_err(|_| {
            ReferenceError::Transport(format!("timed out after {}s", FETCH_TIMEOUT.as_secs()))
        })??;
    let path = source.path.clone();
    tokio::task::spawn_blocking(move || {
        let index = parse_blob(&blob)?;
        if let Err(err) = save_disk(&path, &blob) {
            log::warn!("{err}");
        }
        Ok(index)
    })
    .await
    .map_err(|err| ReferenceError::Transport(err.to_string()))?
}

async fn download(source: &Source) -> Result<Vec<u8>, ReferenceError> {
    let transport = |err: reqwest::Error| ReferenceError::Transport(err.to_string());
    let mut response = source
        .client
        .get(&source.url)
        .header("Accept", "application/zstd, application/json")
        .send()
        .await
        .map_err(transport)?;
    if !response.status().is_success() {
        return Err(ReferenceError::Status(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_BLOB_BYTES as u64)
    {
        return Err(ReferenceError::TooLarge(MAX_BLOB_BYTES));
    }
    let mut blob = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if blob.len() + chunk.len() > MAX_BLOB_BYTES {
            return Err(ReferenceError::TooLarge(MAX_BLOB_BYTES));
        }
        blob.extend_from_slice(&chunk);
    }
    Ok(blob)
}

/// The index in a blob as served: a zstd frame (sniffed by its magic, not by
/// a content type), or plain JSON.
pub fn parse_blob(blob: &[u8]) -> Result<ReferenceIndex, ReferenceError> {
    if !blob.starts_with(&ZSTD_MAGIC) {
        return Ok(ReferenceIndex::parse(blob)?);
    }
    let decoder = ruzstd::decoding::StreamingDecoder::new(blob)
        .map_err(|err| ReferenceError::Decode(err.to_string()))?;
    parse_compressed(decoder, MAX_JSON_BYTES)
}

fn parse_compressed(decoder: impl Read, limit: usize) -> Result<ReferenceIndex, ReferenceError> {
    // One byte beyond the limit distinguishes an exact fit from truncated JSON.
    let mut bounded = decoder.take(limit as u64 + 1);
    let result = ReferenceIndex::from_reader(std::io::BufReader::new(&mut bounded));
    if bounded.limit() == 0 {
        return Err(ReferenceError::TooLarge(limit));
    }
    match result {
        Err(err) if err.is_io() => Err(ReferenceError::Decode(err.to_string())),
        other => other.map_err(ReferenceError::Parse),
    }
}

/// The disk copy and when it was fetched, `None` when there is none.
fn load_disk(path: &Path) -> Result<Option<(ReferenceIndex, SystemTime)>, ReferenceError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let mtime = file.metadata()?.modified()?;
    let mut blob = Vec::new();
    file.take(MAX_BLOB_BYTES as u64 + 1)
        .read_to_end(&mut blob)?;
    if blob.len() > MAX_BLOB_BYTES {
        return Err(ReferenceError::TooLarge(MAX_BLOB_BYTES));
    }
    Ok(Some((parse_blob(&blob)?, mtime)))
}

/// Atomically, through a temporary file next to it.
fn save_disk(path: &Path, blob: &[u8]) -> Result<(), ReferenceError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, blob)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod catalog_tests;

#[cfg(test)]
#[path = "unresolved_tests.rs"]
mod unresolved_tests;
