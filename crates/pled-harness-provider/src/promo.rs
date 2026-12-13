//! Promo windows (a provider's daily discount on a model) for the model lists.
//!
//! Two sources: the table that shipped ([`crate::builtin_promos`]) and the
//! provider's public docs page, read and parsed ([`crate::promo_parse`]). A page
//! that is understood replaces the table for the providers it covers; one that
//! fails, or is not the page we mean, leaves the table alone.
//!
//! Lifecycle, like the reference catalog's and driven by the same calls — no
//! timer, nothing fetched at rest:
//!
//! - [`ensure`](PromoBoard::ensure) (a `ListModels`, the daemon's warm-up) reads
//!   the disk copy once and starts one background fetch for a source whose copy
//!   is missing or older than the TTL; a failed fetch waits [`RETRY_AFTER`].
//! - [`refresh`](PromoBoard::refresh) (the picker's refresh) fetches now.
//! - The disk copy (`promos.json` beside the model catalog) holds at most
//!   [`MAX_SOURCES`] pages of [`crate::promo_parse::MAX_PROMOS`] windows, is read
//!   with a size cap and is replaced whole per page; a copy older than
//!   [`MAX_AGE`] is ignored, so a page that went dark stops deciding.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pled_harness_types::{ModelInfo, Promo};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, OnceCell};

use crate::builtin_promos::{PromoSource, SOURCES};

#[cfg(test)]
#[path = "promo_tests.rs"]
mod promo_tests;

const FILE_VERSION: u32 = 1;
/// After a failed fetch the next automatic attempt waits this long.
const RETRY_AFTER: Duration = Duration::from_secs(15 * 60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A page is ~16 KB as Markdown, ~90 KB as the China HTML.
const MAX_PAGE_BYTES: usize = 1024 * 1024;
const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_SOURCES: usize = 8;
/// A fetched copy older than this no longer decides (the table does again).
const MAX_AGE: Duration = Duration::from_secs(7 * 86_400);

#[derive(Debug, thiserror::Error)]
pub enum PromoError {
    #[error("promo page request failed: {0}")]
    Transport(String),
    #[error("promo page answered HTTP {0}")]
    Status(u16),
    #[error("promo page is larger than {0} bytes")]
    TooLarge(usize),
    #[error("promo cache: {0}")]
    Io(#[from] std::io::Error),
    #[error("promo cache does not parse: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("promo proxy: {0}")]
    Proxy(String),
}

/// The windows one page stated, when they were read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Fetched {
    url: String,
    fetched_at: u64,
    windows: Vec<(String, Promo)>,
}

#[derive(Serialize, Deserialize)]
struct DiskCopy {
    version: u32,
    pages: Vec<Fetched>,
}

struct Setup {
    path: PathBuf,
    ttl: Duration,
    client: reqwest::Client,
}

#[derive(Default)]
struct State {
    pages: Vec<Fetched>,
    last_attempt: Option<Instant>,
    in_flight: Option<Arc<Notify>>,
}

#[derive(Default)]
pub struct PromoBoard {
    setup: RwLock<Option<Arc<Setup>>>,
    disk_read: OnceCell<()>,
    state: Mutex<State>,
    pub(crate) refresh_finished: Notify,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn source_of(url: &str) -> Option<&'static PromoSource> {
    SOURCES.iter().find(|s| s.url == url)
}

impl PromoBoard {
    /// Keep the copy at `path`, refetch pages older than `ttl`, through `proxy`
    /// (the global `[provider] proxy`; `None` inherits the environment's).
    pub fn enable(
        &self,
        path: PathBuf,
        ttl: Duration,
        proxy: Option<&str>,
    ) -> Result<(), PromoError> {
        let setting = pled_harness_net::ProxySetting::resolve(None, proxy)
            .map_err(|err| PromoError::Proxy(err.to_string()))?;
        let client = pled_harness_net::client_builder(&setting)
            .map_err(|err| PromoError::Proxy(err.to_string()))?
            .connect_timeout(CONNECT_TIMEOUT)
            .user_agent(format!("pled/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|err| PromoError::Transport(err.to_string()))?;
        *self.setup.write().unwrap_or_else(|p| p.into_inner()) =
            Some(Arc::new(Setup { path, ttl, client }));
        Ok(())
    }

    /// The window for `model` at `provider`: what a fetched page says for that
    /// provider, else the shipped table. Never waits, never fetches.
    pub fn promo_for(&self, provider: &str, model: &str) -> Option<Promo> {
        let state = self.lock();
        let decided = state.pages.iter().find(|page| {
            now_secs().saturating_sub(page.fetched_at) < MAX_AGE.as_secs()
                && source_of(&page.url).is_some_and(|s| s.providers.contains(&provider))
        });
        match decided {
            Some(page) => page
                .windows
                .iter()
                .find(|(known, _)| known == model)
                .map(|(_, promo)| with_note(promo, provider)),
            None => crate::builtin_promos::lookup(provider, model),
        }
    }

    /// Set [`ModelInfo::promo`] on every row a window is known for.
    pub fn apply(&self, models: &mut [ModelInfo]) {
        for model in models {
            model.promo = self.promo_for(&model.route.provider, &model.route.model);
        }
    }

    /// The `Notify` a fetch in flight trips when it ends; `None` when idle.
    pub fn in_flight(&self) -> Option<Arc<Notify>> {
        self.lock().in_flight.clone()
    }

    /// Load the disk copy if that has not happened yet, and start a background
    /// fetch when a page's copy is missing or older than the TTL.
    pub async fn ensure(self: &Arc<Self>) {
        let Some(setup) = self.setup() else {
            return;
        };
        self.disk_read
            .get_or_init(|| async {
                let path = setup.path.clone();
                match tokio::task::spawn_blocking(move || load_disk(&path)).await {
                    Ok(Ok(pages)) => {
                        let mut state = self.lock();
                        if state.pages.is_empty() {
                            state.pages = pages;
                        }
                    }
                    Ok(Err(err)) => log::warn!("{err}; refetching"),
                    Err(err) => log::warn!("reading the promo cache failed: {err}"),
                }
            })
            .await;
        let start = {
            let mut state = self.lock();
            let stale = SOURCES.iter().any(|source| {
                state
                    .pages
                    .iter()
                    .find(|page| page.url == source.url)
                    .is_none_or(|page| {
                        now_secs().saturating_sub(page.fetched_at) > setup.ttl.as_secs()
                    })
            });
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
                this.run_fetch(&setup).await;
            });
        }
    }

    /// Fetch now, whatever the copy's age; joins a fetch already in flight.
    pub async fn refresh(&self) {
        let Some(setup) = self.setup() else {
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
            None => self.run_fetch(&setup).await,
        }
    }

    /// Every source once; the `in_flight` entry is cleared and its waiters
    /// woken at the end whatever happens (the guard runs on cancellation too).
    async fn run_fetch(&self, setup: &Setup) {
        struct Done<'a>(&'a PromoBoard);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                if let Some(notify) = self.0.lock().in_flight.take() {
                    notify.notify_waiters();
                }
                self.0.refresh_finished.notify_one();
            }
        }
        let _done = Done(self);
        let mut any = false;
        for source in SOURCES.iter().take(MAX_SOURCES) {
            match fetch(setup, source).await {
                Ok(Some(page)) => {
                    any = true;
                    let mut state = self.lock();
                    state.pages.retain(|known| known.url != page.url);
                    state.pages.push(page);
                }
                Ok(None) => log::debug!("{} is not the promo page we know", source.url),
                Err(err) => log::warn!("{}: {err}", source.url),
            }
        }
        if any {
            let pages = self.lock().pages.clone();
            let path = setup.path.clone();
            if let Err(err) = tokio::task::spawn_blocking(move || save_disk(&path, &pages))
                .await
                .map_err(|err| PromoError::Transport(err.to_string()))
                .and_then(|saved| saved)
            {
                log::warn!("{err}");
            }
        }
    }

    fn setup(&self) -> Option<Arc<Setup>> {
        self.setup.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// A fetched window carries the table's note for that provider, so the tooltip
/// reads the same whichever source decided.
fn with_note(promo: &Promo, provider: &str) -> Promo {
    let mut promo = promo.clone();
    promo.note = crate::builtin_promos::note_for(provider);
    promo
}

/// GET one page and read its windows; `None` when the page is not the one we
/// mean (no anchor text), so its silence is not read as "no promos".
async fn fetch(setup: &Setup, source: &PromoSource) -> Result<Option<Fetched>, PromoError> {
    let transport = |err: reqwest::Error| PromoError::Transport(err.to_string());
    let body = tokio::time::timeout(FETCH_TIMEOUT, async {
        let mut response = setup
            .client
            .get(source.url)
            .header("Accept", "text/markdown, text/html;q=0.9")
            .send()
            .await
            .map_err(transport)?;
        if !response.status().is_success() {
            return Err(PromoError::Status(response.status().as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_PAGE_BYTES as u64)
        {
            return Err(PromoError::TooLarge(MAX_PAGE_BYTES));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            if body.len() + chunk.len() > MAX_PAGE_BYTES {
                return Err(PromoError::TooLarge(MAX_PAGE_BYTES));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    })
    .await
    .map_err(|_| {
        PromoError::Transport(format!("timed out after {}s", FETCH_TIMEOUT.as_secs()))
    })??;
    Ok(read_page(source, &String::from_utf8_lossy(&body)))
}

/// The windows `page` states for `source`, `None` when it is not the page.
fn read_page(source: &PromoSource, page: &str) -> Option<Fetched> {
    if !page.contains(source.anchor) {
        return None;
    }
    Some(Fetched {
        url: source.url.to_string(),
        fetched_at: now_secs(),
        windows: crate::promo_parse::parse(page, source.default_utc_offset_min),
    })
}

fn load_disk(path: &Path) -> Result<Vec<Fetched>, PromoError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(PromoError::TooLarge(MAX_FILE_BYTES));
    }
    let copy: DiskCopy = serde_json::from_slice(&bytes)?;
    if copy.version != FILE_VERSION {
        return Ok(Vec::new());
    }
    // Only pages this build still knows, with windows it still accepts.
    let mut pages: Vec<Fetched> = copy
        .pages
        .into_iter()
        .filter(|page| source_of(&page.url).is_some())
        .take(MAX_SOURCES)
        .collect();
    for page in &mut pages {
        page.windows.retain(|(_, promo)| promo.is_valid());
        page.windows.truncate(crate::promo_parse::MAX_PROMOS);
    }
    Ok(pages)
}

/// Atomically, through a temporary file next to it.
fn save_disk(path: &Path, pages: &[Fetched]) -> Result<(), PromoError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let copy = serde_json::to_vec(&DiskCopy {
        version: FILE_VERSION,
        pages: pages.to_vec(),
    })?;
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, copy)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
}

#[cfg(test)]
impl PromoBoard {
    /// Put a page's windows in as if fetched `age` ago.
    fn install(&self, url: &str, windows: Vec<(String, Promo)>, age: Duration) {
        let mut state = self.lock();
        state.pages.retain(|page| page.url != url);
        state.pages.push(Fetched {
            url: url.to_string(),
            fetched_at: now_secs() - age.as_secs(),
            windows,
        });
    }
}
