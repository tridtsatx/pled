//! Persistent on-disk and in-memory model catalog cache.

use std::collections::BTreeMap;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pled_harness_types::ModelInfo;
use serde::{Deserialize, Serialize};

use crate::{Provider, ProviderError};

#[cfg(test)]
#[path = "catalog_cache_tests.rs"]
mod catalog_cache_tests;
#[cfg(test)]
#[path = "catalog_empty_tests.rs"]
mod catalog_empty_tests;
#[cfg(test)]
#[path = "catalog_fallback_tests.rs"]
mod catalog_fallback_tests;
#[cfg(test)]
#[path = "catalog_nowait_tests.rs"]
mod catalog_nowait_tests;

/// v4: entries cached before it carry an inferred `low/medium/high` effort list
/// for models whose catalog stated none (now `None`), and date-laden or
/// undotted display names (`Claude Opus 5 5`). v5: entries cached before it
/// carry the provider-wide `context_window` fallback as if `/models` stated it.
/// v6: the same for the Anthropic, Codex and Devin rows (and their built-in
/// 200k / 128k defaults), which now hold only a stated window.
/// v7: static builtin fallback models are no longer merged into live catalogs.
/// v8: earlier Codex rows guessed vision even when the catalog stated otherwise.
/// v9: a removed local price override must not survive as a provider's stated rate.
/// v10: earlier entries cached `qwen-audio-3.0-*` with wrong kinds/audio flags (TTS and
/// realtime marked `supports_audio`, ASR downgraded from `stt` to `chat`).
pub const CATALOG_CACHE_VERSION: u32 = 10;
pub const DEFAULT_MAX_MODELS_PER_PROVIDER: usize = 500;
pub const DEFAULT_CATALOG_TTL_SECS: u64 = 86400;
/// Provider HTTP clients bound connect only — without this a server that
/// accepts the socket but stalls the body would hold the in-flight slot
/// (and every `ListModels` waiting on it) forever.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(20);
/// After a failed refresh, a stale or cold read leaves the provider alone this
/// long instead of starting another fetch on every `ListModels`; each further
/// consecutive failure doubles it, up to [`MAX_RETRY_AFTER`].
const RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(15 * 60);

/// The last failed refresh of one provider and how many failed in a row.
#[derive(Clone, Copy)]
struct Failure {
    at: Instant,
    streak: u32,
}

impl Failure {
    /// How long a read leaves the provider alone after this failure.
    fn backoff(self) -> Duration {
        let doublings = self.streak.saturating_sub(1).min(16);
        RETRY_AFTER
            .saturating_mul(1 << doublings)
            .min(MAX_RETRY_AFTER)
    }

    fn holds(self) -> bool {
        self.at.elapsed() < self.backoff()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CatalogDiskCache {
    pub version: u32,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderCacheRecord>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderCacheRecord {
    pub fetched_at: u64,
    pub models: Vec<ModelInfo>,
}

/// Load cache from disk. Returns `None` on missing, corrupt, or version-mismatched files.
pub fn load_disk_cache(path: &Path) -> Option<CatalogDiskCache> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return None;
        }
        Err(err) => {
            let path_display = path.display();
            log::warn!("failed to read model catalog cache at {path_display}: {err}");
            return None;
        }
    };

    let cache: CatalogDiskCache = match serde_json::from_reader(BufReader::new(file)) {
        Ok(c) => c,
        Err(err) => {
            let path_display = path.display();
            log::warn!("failed to parse model catalog cache at {path_display}: {err}");
            return None;
        }
    };

    if cache.version != CATALOG_CACHE_VERSION {
        let path_display = path.display();
        let got_version = cache.version;
        log::warn!(
            "model catalog cache version mismatch at {path_display} (expected {CATALOG_CACHE_VERSION}, got {got_version}); discarding"
        );
        return None;
    }

    Some(cache)
}

/// Persist cache to disk atomically via temporary file.
pub fn save_disk_cache(path: &Path, cache: &CatalogDiskCache) {
    if let Some(parent) = path.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        let parent_display = parent.display();
        log::warn!("failed to create catalog cache dir {parent_display}: {err}");
        return;
    }

    let pid = std::process::id();
    let tmp_path = format!("{}.tmp.{pid}", path.display());
    let written = std::fs::File::create(&tmp_path).and_then(|file| {
        let mut writer = BufWriter::new(file);
        serde_json::to_writer_pretty(&mut writer, cache)?;
        writer.flush()
    });
    if let Err(err) = written {
        log::warn!("failed to write temp catalog cache to {tmp_path}: {err}");
        let _ = std::fs::remove_file(&tmp_path);
        return;
    }

    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let path_display = path.display();
        log::warn!("failed to rename {tmp_path} to {path_display}: {err}");
        let _ = std::fs::remove_file(&tmp_path);
    }
}

pub struct CatalogCache {
    cache_path: RwLock<Option<PathBuf>>,
    ttl_secs: AtomicU64,
    max_models_per_provider: usize,
    memory: Mutex<BTreeMap<String, ProviderCacheRecord>>,
    in_flight: Mutex<BTreeMap<String, Arc<tokio::sync::Notify>>>,
    pub(crate) refresh_finished: tokio::sync::Notify,
    /// Each provider's last failed refresh (one entry per provider, dropped on
    /// success and on `invalidate`); gates automatic retries with a bounded,
    /// doubling back-off. Only an explicit `force_refresh` ignores it.
    failed_at: Mutex<BTreeMap<String, Failure>>,
    disk_lock: Mutex<()>,
    /// Bumped whenever a provider's list in memory changes, so answers derived from the
    /// lists (the registry's route → tier cache) know they are stale.
    generation: AtomicU64,
}

impl CatalogCache {
    pub fn new(cache_path: Option<PathBuf>, ttl_secs: u64, max_models_per_provider: usize) -> Self {
        let memory = if let Some(ref path) = cache_path {
            load_disk_cache(path)
                .map(|c| c.providers)
                .unwrap_or_default()
        } else {
            BTreeMap::new()
        };

        Self {
            cache_path: RwLock::new(cache_path),
            ttl_secs: AtomicU64::new(ttl_secs),
            max_models_per_provider,
            memory: Mutex::new(memory),
            in_flight: Mutex::new(BTreeMap::new()),
            refresh_finished: tokio::sync::Notify::new(),
            failed_at: Mutex::new(BTreeMap::new()),
            disk_lock: Mutex::new(()),
            generation: AtomicU64::new(0),
        }
    }

    pub fn set_cache_path(&self, path: PathBuf) {
        // The daemon also sets up learned efforts here, after new already loaded this path.
        if self
            .cache_path
            .read()
            .is_ok_and(|p| p.as_ref() == Some(&path))
        {
            return;
        }
        if let Some(disk) = load_disk_cache(&path) {
            let mut mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
            for (k, v) in disk.providers {
                mem.entry(k).or_insert(v);
            }
            self.bump_generation();
        }
        if let Ok(mut p) = self.cache_path.write() {
            *p = Some(path);
        }
    }

    pub fn set_ttl_secs(&self, ttl: u64) {
        self.ttl_secs.store(ttl, Ordering::SeqCst);
    }

    pub fn ttl_secs(&self) -> u64 {
        self.ttl_secs.load(Ordering::Relaxed)
    }

    pub fn max_models_per_provider(&self) -> usize {
        self.max_models_per_provider
    }

    /// Changes every time a provider's list in memory is replaced, added or dropped.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn get_cached_models(&self, provider_id: &str) -> Option<Vec<ModelInfo>> {
        let mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
        mem.get(provider_id).map(|r| r.models.clone())
    }

    /// The window the cached `/models` row for `model` states, without
    /// cloning the list.
    pub fn stated_context_window(&self, provider_id: &str, model: &str) -> Option<u32> {
        let mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
        mem.get(provider_id)?
            .models
            .iter()
            .find(|m| m.route.model == model)?
            .context_window
    }

    /// The cached `/models` row for `model`, as the provider listed it (not yet
    /// enriched from the reference catalog).
    pub fn stated_model(&self, provider_id: &str, model: &str) -> Option<ModelInfo> {
        let mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
        mem.get(provider_id)?
            .models
            .iter()
            .find(|m| m.route.model == model)
            .cloned()
    }

    pub fn seed_memory_cache(&self, provider_id: &str, fetched_at: u64, models: Vec<ModelInfo>) {
        let mut mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
        mem.insert(
            provider_id.to_string(),
            ProviderCacheRecord { fetched_at, models },
        );
        drop(mem);
        self.bump_generation();
    }

    /// Drop everything cached for one provider: memory, disk, and any refresh
    /// currently in flight.
    ///
    /// Called from registry hot reload. A provider entry that changed (new
    /// `base_url`, new `path`, new `catalog`) may now answer `/models` with a
    /// different answer, so serving the pre-reload list would be stale by
    /// definition. The in-flight entry is cleared too, so a refresh started
    /// against the old transport cannot re-seed the cache afterwards — that is
    /// the one race a plain "remove the key" would leave open.
    ///
    /// Removing from disk is a read-modify-write under `disk_lock`, so a
    /// concurrent `persist_provider_record` for a *different* provider is not
    /// lost.
    pub fn invalidate(&self, provider_id: &str) {
        self.memory
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(provider_id);
        self.bump_generation();
        self.in_flight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(provider_id);
        self.failed_at
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(provider_id);

        let path = {
            let guard = self.cache_path.read().unwrap_or_else(|p| p.into_inner());
            guard.clone()
        };
        let Some(path) = path else { return };

        let _lock = self.disk_lock.lock().unwrap_or_else(|p| p.into_inner());
        let Some(mut disk_cache) = load_disk_cache(&path) else {
            return;
        };
        if disk_cache.providers.remove(provider_id).is_some() {
            save_disk_cache(&path, &disk_cache);
        }
    }

    fn read_provider_from_disk(&self, provider_id: &str) -> Option<ProviderCacheRecord> {
        let path = self
            .cache_path
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()?;
        load_disk_cache(&path)?.providers.remove(provider_id)
    }

    fn persist_provider_record(
        &self,
        provider_id: &str,
        provider: &dyn Provider,
        mut record: ProviderCacheRecord,
    ) {
        let path = {
            let guard = self.cache_path.read().unwrap_or_else(|p| p.into_inner());
            guard.clone()
        };
        let Some(path) = path else { return };

        // Direct rates (including [pricing]) are resolved anew on each run.
        // Only a price supplied by /models itself belongs to the disk catalog.
        for model in &mut record.models {
            if model.pricing.is_some()
                && provider.model_info(&model.route.model).pricing == model.pricing
            {
                model.pricing = None;
            }
        }
        let _lock = self.disk_lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut disk_cache = load_disk_cache(&path).unwrap_or_else(|| CatalogDiskCache {
            version: CATALOG_CACHE_VERSION,
            providers: BTreeMap::new(),
        });
        disk_cache.providers.insert(provider_id.to_string(), record);
        save_disk_cache(&path, &disk_cache);
    }

    /// Start a refresh for `provider_id` unless one is already running or the
    /// last one failed less than [`RETRY_AFTER`] ago. Returns a waiter on the
    /// refresh now in flight (the new one or the running one), taken under the
    /// lock so a refresh that ends right away cannot slip past it.
    fn trigger_background_refresh(
        self: &Arc<Self>,
        provider_id: &str,
        provider: &Arc<dyn Provider>,
    ) -> Option<tokio::sync::futures::OwnedNotified> {
        let (waiter, should_spawn) = {
            let mut in_flight = self.in_flight.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(existing) = in_flight.get(provider_id) {
                (Some(Arc::clone(existing).notified_owned()), false)
            } else if self
                .failed_at
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(provider_id)
                .is_some_and(|failure| failure.holds())
            {
                (None, false)
            } else {
                let notify = Arc::new(tokio::sync::Notify::new());
                let waiter = Arc::clone(&notify).notified_owned();
                in_flight.insert(provider_id.to_string(), notify);
                (Some(waiter), true)
            }
        };

        if should_spawn {
            let cache = Arc::clone(self);
            let provider = Arc::clone(provider);
            let pid = provider_id.to_string();
            tokio::spawn(async move {
                let _ = cache.perform_refresh(&pid, provider.as_ref()).await;
            });
        }
        waiter
    }

    async fn perform_refresh(&self, provider_id: &str, provider: &dyn Provider) -> Vec<ModelInfo> {
        struct InFlightGuard<'a> {
            cache: &'a CatalogCache,
            id: &'a str,
        }
        impl Drop for InFlightGuard<'_> {
            fn drop(&mut self) {
                let notify = {
                    let mut in_flight = self
                        .cache
                        .in_flight
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    in_flight.remove(self.id)
                };
                if let Some(n) = notify {
                    n.notify_waiters();
                }
                // Reload can invalidate the slot while this fetch is still running.
                self.cache.refresh_finished.notify_one();
            }
        }
        let _guard = InFlightGuard {
            cache: self,
            id: provider_id,
        };

        let fetched = match tokio::time::timeout(REFRESH_TIMEOUT, provider.refresh_models()).await {
            Ok(res) => res,
            Err(_) => Err(ProviderError::Transport(format!(
                "model catalog request timed out after {}s",
                REFRESH_TIMEOUT.as_secs()
            ))),
        };
        // An empty answer is a transient failure until proven otherwise (a CLI
        // not signed in yet, a gateway hiccup): it never replaces a populated
        // entry and is never stored, so it cannot pin an empty picker for the
        // whole TTL. It backs off like an error instead.
        let fetched = match fetched {
            Ok(models) if models.is_empty() => Err(ProviderError::Transport(
                "provider returned an empty model list".to_owned(),
            )),
            other => other,
        };
        match fetched {
            Ok(mut models) => {
                if models.len() > self.max_models_per_provider {
                    models.truncate(self.max_models_per_provider);
                }
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let record = ProviderCacheRecord {
                    fetched_at: now,
                    models: models.clone(),
                };
                {
                    let mut mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
                    mem.insert(provider_id.to_string(), record.clone());
                }
                self.bump_generation();
                self.persist_provider_record(provider_id, provider, record);
                self.failed_at
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(provider_id);
                models
            }
            Err(err) => {
                let streak = {
                    let mut failed = self.failed_at.lock().unwrap_or_else(|p| p.into_inner());
                    let streak = failed.get(provider_id).map_or(0, |f| f.streak) + 1;
                    failed.insert(
                        provider_id.to_string(),
                        Failure {
                            at: Instant::now(),
                            streak,
                        },
                    );
                    streak
                };
                log::warn!(
                    "failed to refresh models for provider '{provider_id}' ({streak} in a row): {err}"
                );
                // The static fallback is only shown, never stored: the next
                // read after the back-off fetches again.
                let mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
                mem.get(provider_id)
                    .map(|r| r.models.clone())
                    .unwrap_or_else(|| provider.fallback_models())
            }
        }
    }

    /// The cached list for `provider_id` (memory, then disk), starting a
    /// background refresh when it is older than the TTL. The waiter, when
    /// there is one, follows that refresh.
    fn read_cached(
        self: &Arc<Self>,
        provider_id: &str,
        provider: &Arc<dyn Provider>,
    ) -> Option<(Vec<ModelInfo>, Option<tokio::sync::futures::OwnedNotified>)> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let ttl = self.ttl_secs.load(Ordering::Relaxed);

        let cached_record = {
            let mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
            mem.get(provider_id).cloned()
        };
        let record = match cached_record {
            Some(rec) => rec,
            None => {
                let rec = self.read_provider_from_disk(provider_id)?;
                self.memory
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(provider_id.to_string(), rec.clone());
                self.bump_generation();
                rec
            }
        };
        provider.restore_catalog(&record.models);
        let is_stale = now.saturating_sub(record.fetched_at) > ttl;
        let waiter = is_stale
            .then(|| self.trigger_background_refresh(provider_id, provider))
            .flatten();
        Some((record.models, waiter))
    }

    /// What is known for `provider_id` right now, never waiting on the
    /// network: the cached list (a stale one starts a background refresh), or
    /// -- when nothing was ever cached -- the provider's static fallback while a
    /// background fetch fills the cache. The waiter resolves when that refresh
    /// ends, so the caller can announce the new list.
    pub fn models_nowait(
        self: &Arc<Self>,
        provider_id: &str,
        provider: &Arc<dyn Provider>,
    ) -> (Vec<ModelInfo>, Option<tokio::sync::futures::OwnedNotified>) {
        match self.read_cached(provider_id, provider) {
            Some(known) => known,
            None => {
                let waiter = self.trigger_background_refresh(provider_id, provider);
                (provider.fallback_models(), waiter)
            }
        }
    }

    /// Retrieve models for `provider_id`. Serves immediately if present in memory or
    /// on disk; triggers background refresh if stale; performs cold fetch if absent.
    pub async fn get_models_for_provider(
        self: &Arc<Self>,
        provider_id: &str,
        provider: &Arc<dyn Provider>,
    ) -> Vec<ModelInfo> {
        if let Some((models, _)) = self.read_cached(provider_id, provider) {
            return models;
        }
        // Nothing cached and the last fetch failed a moment ago: do not make
        // every caller wait out another failing request.
        if self
            .failed_at
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(provider_id)
            .is_some_and(|failure| failure.holds())
        {
            return provider.fallback_models();
        }

        let wait = {
            let mut in_flight = self.in_flight.lock().unwrap_or_else(|p| p.into_inner());
            match in_flight.get(provider_id) {
                // `notified_owned` snapshots the notify_waiters counter while
                // the entry is still locked in — before the runner can remove
                // it and call `notify_waiters` — so the wakeup cannot slip
                // between the lookup and the `.await`.
                Some(existing) => Some(Arc::clone(existing).notified_owned()),
                None => {
                    in_flight.insert(
                        provider_id.to_string(),
                        Arc::new(tokio::sync::Notify::new()),
                    );
                    None
                }
            }
        };

        if let Some(notified) = wait {
            notified.await;
            // The refresh this call waited on may have failed: show the same
            // fallback its starter got instead of an empty list.
            let mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
            mem.get(provider_id)
                .map(|r| r.models.clone())
                .unwrap_or_else(|| provider.fallback_models())
        } else {
            self.perform_refresh(provider_id, provider.as_ref()).await
        }
    }

    /// Force a synchronous refresh for `provider_id`, bypassing the TTL.
    ///
    /// Dedupes against a refresh already running for the provider (a stale-hit
    /// `trigger_background_refresh` or another `force_refresh`): the caller
    /// then waits on that refresh's `Notify` and serves what it cached rather
    /// than starting a second fetch.
    pub async fn force_refresh(
        &self,
        provider_id: &str,
        provider: &Arc<dyn Provider>,
    ) -> Vec<ModelInfo> {
        let wait = {
            let mut in_flight = self.in_flight.lock().unwrap_or_else(|p| p.into_inner());
            match in_flight.get(provider_id) {
                // `notified_owned` snapshots the notify_waiters counter at
                // creation; creating it while the entry is still locked in —
                // i.e. before the runner can drop the entry and call
                // `notify_waiters` — means the wakeup cannot be missed, even
                // if the refresh finishes before the `.await` is polled.
                Some(existing) => Some(Arc::clone(existing).notified_owned()),
                None => {
                    in_flight.insert(
                        provider_id.to_string(),
                        Arc::new(tokio::sync::Notify::new()),
                    );
                    None
                }
            }
        };

        // The in_flight lock is dropped before either await, same as in
        // `get_models_for_provider` — a Mutex is never held across one.
        if let Some(notified) = wait {
            notified.await;
            // The refresh this call waited on may have failed: show the same
            // fallback its starter got instead of an empty list.
            let mem = self.memory.lock().unwrap_or_else(|p| p.into_inner());
            mem.get(provider_id)
                .map(|r| r.models.clone())
                .unwrap_or_else(|| provider.fallback_models())
        } else {
            self.perform_refresh(provider_id, provider.as_ref()).await
        }
    }

    /// The `Notify` a refresh currently running for `provider_id` trips on
    /// completion. Watchers use it to follow a background refresh without
    /// starting one; `None` means nothing is in flight.
    pub fn refresh_in_flight(&self, provider_id: &str) -> Option<Arc<tokio::sync::Notify>> {
        let in_flight = self.in_flight.lock().unwrap_or_else(|p| p.into_inner());
        in_flight.get(provider_id).cloned()
    }
}

#[cfg(test)]
impl CatalogCache {
    /// Pretend the last failed refresh of `provider_id` happened `ago` earlier.
    pub(crate) fn age_failure(&self, provider_id: &str, ago: Duration) {
        let mut failed = self.failed_at.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(failure) = failed.get_mut(provider_id)
            && let Some(at) = failure.at.checked_sub(ago)
        {
            failure.at = at;
        }
    }
}
