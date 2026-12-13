//! Ranking resolvers and serving lookups from the fastest one.
//!
//! A measurement probes every candidate at once and ranks the ones that
//! answered by warm round trip. Lookups go to the best candidate; a candidate
//! whose transport fails is marked failed and the next one takes over. When
//! none is left, lookups fall back to the system resolver and the status
//! carries a warning. A measurement runs at start (unless a fresh pick is
//! cached), on [`Selector::retest`], when the config changes, and after network
//! errors ([`Selector::note_network_error`], at most once per
//! [`RETEST_DEBOUNCE`]). Nothing runs on a timer.

use std::future::Future;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pled_harness_types::network::MAX_STATUS_CANDIDATES;
use pled_harness_types::{DnsCandidateStatus, DnsMode};

use super::candidates::{Candidate, Refused};
use super::identity_wire::Identity;
use super::measurement::{self, truncate};
use super::pick_cache::{self, PickCache, Ranked};

/// One candidate's whole probe (cold lookup + warm lookup) must finish within this.
pub(super) const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// Automatic re-measurements (network errors, system fallback) are this far apart at least.
pub(crate) const RETEST_DEBOUNCE: Duration = Duration::from_secs(120);
/// A measurement is reused this long.
pub(crate) const PICK_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// Longest error text kept per candidate.
pub(super) const MAX_ERROR_CHARS: usize = 160;

/// Why a lookup through a resolver did not produce addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LookupError {
    /// The resolver answered: the name has no address (NXDOMAIN / NODATA).
    NoRecords,
    /// The resolver could not be reached or did not answer.
    Failed(String),
}

/// What the selector needs from the outside world; faked in tests.
pub(crate) trait Backend: Send + Sync + 'static {
    /// Round trip of a lookup over an established connection to `candidate`.
    fn probe(&self, candidate: &Candidate)
    -> impl Future<Output = Result<Duration, String>> + Send;
    /// What the plain resolver of `candidate` says about itself (CHAOS TXT
    /// `id.server` / `hostname.bind`); bounded by its own timeout.
    fn identity(&self, candidate: &Candidate) -> impl Future<Output = Identity> + Send;
    fn lookup(
        &self,
        candidate: &Candidate,
        name: &str,
    ) -> impl Future<Output = Result<Vec<IpAddr>, LookupError>> + Send;
    fn system_lookup(&self, name: &str)
    -> impl Future<Output = Result<Vec<IpAddr>, String>> + Send;
    /// Drop connections to every candidate but `keep`.
    fn retain(&self, keep: Option<&str>);
}

#[derive(Default)]
struct State {
    mode: Option<DnsMode>,
    candidates: Vec<Candidate>,
    /// Config entries that produced no candidate.
    refused: Vec<Refused>,
    fingerprint: String,
    /// Bumped on every reconfigure: a measurement of an older config is dropped.
    generation: u64,
    /// Last measurement: answered candidates fastest first, then failed ones.
    ranking: Vec<Ranked>,
    measured_at: Option<i64>,
    measuring: bool,
    fallback: Option<String>,
    last_auto_retest: Option<Instant>,
    /// A lookup saw a resolver fail (or fell back to the system): the owner
    /// should re-measure ([`Selector::take_retest_wanted`]).
    retest_wanted: bool,
}

impl State {
    fn usable(&self) -> impl Iterator<Item = (usize, &Ranked)> {
        self.ranking
            .iter()
            .enumerate()
            .filter(|(_, r)| r.is_usable())
    }

    fn candidate(&self, id: &str) -> Option<&Candidate> {
        self.candidates.iter().find(|c| c.id == id)
    }

    fn fresh(&self, now: i64) -> bool {
        !self.ranking.is_empty()
            && self
                .measured_at
                .is_some_and(|at| now.saturating_sub(at) < PICK_TTL.as_secs() as i64)
    }
}

pub(crate) struct Selector<B: Backend> {
    backend: B,
    state: Mutex<State>,
    /// Held for the length of a measurement; lookups that need one wait on it.
    measure_lock: tokio::sync::Mutex<()>,
    cache_path: Option<std::path::PathBuf>,
    on_change: Box<dyn Fn() + Send + Sync>,
}

impl<B: Backend> Selector<B> {
    pub(crate) fn new(
        backend: B,
        cache_path: Option<std::path::PathBuf>,
        on_change: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            backend,
            state: Mutex::new(State::default()),
            measure_lock: tokio::sync::Mutex::new(()),
            cache_path,
            on_change,
        }
    }

    pub(crate) fn backend(&self) -> &B {
        &self.backend
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Apply a config. A change of candidates drops the ranking (reusing a cached
    /// pick of the same candidates when fresh). Returns whether a measurement is
    /// needed now.
    pub(crate) fn configure(
        &self,
        mode: DnsMode,
        candidates: Vec<Candidate>,
        refused: Vec<Refused>,
        fingerprint: String,
        now: i64,
    ) -> bool {
        let mut state = self.lock();
        let same = state.mode == Some(mode) && state.fingerprint == fingerprint;
        state.refused = refused;
        if same {
            return false;
        }
        state.mode = Some(mode);
        state.candidates = candidates;
        state.fingerprint = fingerprint;
        state.generation += 1;
        state.ranking.clear();
        state.measured_at = None;
        state.fallback = None;
        state.last_auto_retest = None;
        if let Some(cache) = self
            .cache_path
            .as_deref()
            .and_then(|path| pick_cache::load(path, &state.fingerprint, now))
        {
            state.ranking = cache
                .ranking
                .into_iter()
                .filter(|r| state.candidates.iter().any(|c| c.id == r.id))
                .collect();
            state.measured_at = Some(cache.measured_at);
        }
        state.fallback = fallback_warning(&state);
        let needs = mode != DnsMode::System && !state.candidates.is_empty() && !state.fresh(now);
        drop(state);
        self.backend.retain(None);
        (self.on_change)();
        needs
    }

    /// Measure unless a fresh ranking exists (a lookup calls this first).
    pub(crate) async fn ensure_measured(&self, now: i64) {
        if !self.needs_measurement(now) {
            return;
        }
        let _guard = self.measure_lock.lock().await;
        if self.needs_measurement(now) {
            self.measure_locked(now).await;
        }
    }

    fn needs_measurement(&self, now: i64) -> bool {
        let state = self.lock();
        state.mode.is_some_and(|m| m != DnsMode::System)
            && !state.candidates.is_empty()
            && !state.fresh(now)
    }

    /// Mark a measurement as coming (so a status taken now says so); `false`
    /// when there is nothing to measure.
    pub(crate) fn begin_retest(&self) -> bool {
        let mut state = self.lock();
        let can = state.mode.is_some_and(|m| m != DnsMode::System) && !state.candidates.is_empty();
        if can {
            state.measuring = true;
        }
        can
    }

    /// Measure now, whatever is cached (manual re-test, network error).
    pub(crate) async fn retest(&self, now: i64) {
        let _guard = self.measure_lock.lock().await;
        self.measure_locked(now).await;
    }

    async fn measure_locked(&self, now: i64) {
        let snapshot = {
            let mut state = self.lock();
            let can =
                state.mode.is_some_and(|m| m != DnsMode::System) && !state.candidates.is_empty();
            state.measuring = can;
            can.then(|| (state.candidates.clone(), state.generation))
        };
        (self.on_change)();
        let Some((candidates, generation)) = snapshot else {
            return;
        };

        let ranking = measurement::measure(&self.backend, &candidates).await;

        let mut state = self.lock();
        state.measuring = false;
        if state.generation != generation {
            // The config changed meanwhile; its own measurement owns the state.
            drop(state);
            (self.on_change)();
            return;
        }
        state.ranking = ranking;
        state.measured_at = Some(now);
        state.fallback = fallback_warning(&state);
        let active = state.usable().next().map(|(_, r)| r.id.clone());
        let cache = PickCache {
            fingerprint: state.fingerprint.clone(),
            measured_at: now,
            ranking: state.ranking.clone(),
        };
        drop(state);
        match &active {
            Some(id) => log::info!("dns: using {id}"),
            None => log::warn!("dns: no encrypted resolver answered; using the system resolver"),
        }
        self.backend.retain(active.as_deref());
        if let Some(path) = &self.cache_path {
            pick_cache::save(path, &cache);
        }
        (self.on_change)();
    }

    /// Addresses of `name`: the best usable candidate first, the next on a
    /// transport failure, the system resolver when the name does not exist
    /// publicly (split-horizon and VPN names) or no candidate is left.
    pub(crate) async fn lookup(&self, name: &str, now: i64) -> Result<Vec<IpAddr>, String> {
        if self.lock().mode.is_none_or(|m| m == DnsMode::System) {
            return self.backend.system_lookup(name).await;
        }
        self.ensure_measured(now).await;
        let mut tried = Vec::new();
        loop {
            let next = {
                let state = self.lock();
                state
                    .usable()
                    .find(|(_, r)| !tried.contains(&r.id))
                    .and_then(|(_, r)| state.candidate(&r.id).cloned())
            };
            let Some(candidate) = next else {
                break;
            };
            tried.push(candidate.id.clone());
            match self.backend.lookup(&candidate, name).await {
                Ok(ips) if !ips.is_empty() => {
                    if tried.len() > 1 {
                        self.backend.retain(Some(&candidate.id));
                        (self.on_change)();
                    }
                    return Ok(ips);
                }
                Ok(_) | Err(LookupError::NoRecords) => {
                    return self.backend.system_lookup(name).await;
                }
                Err(LookupError::Failed(error)) => {
                    log::warn!("dns: {} failed for {name}: {error}", candidate.id);
                    self.mark_failed(&candidate.id, &error);
                }
            }
        }
        if self.enter_fallback() {
            (self.on_change)();
        }
        self.backend.system_lookup(name).await
    }

    fn mark_failed(&self, id: &str, error: &str) {
        let mut state = self.lock();
        state.retest_wanted = true;
        if let Some(entry) = state.ranking.iter_mut().find(|r| r.id == id) {
            entry.latency_ms = None;
            entry.error = Some(truncate(error));
        }
        // Failed entries go last; the order of the others is kept.
        state.ranking.sort_by_key(Ranked::order_key);
    }

    /// Mark the fallback; returns whether it is new.
    fn enter_fallback(&self) -> bool {
        let mut state = self.lock();
        state.retest_wanted = true;
        let warning = fallback_warning(&state);
        let changed = state.fallback != warning;
        state.fallback = warning;
        changed
    }

    /// A network error happened (failed lookup, refused connection): measure
    /// again, at most once per [`RETEST_DEBOUNCE`].
    pub(crate) fn should_auto_retest(&self, now: Instant) -> bool {
        let mut state = self.lock();
        if state.mode.is_none_or(|m| m == DnsMode::System) || state.candidates.is_empty() {
            return false;
        }
        if state
            .last_auto_retest
            .is_some_and(|last| now.duration_since(last) < RETEST_DEBOUNCE)
        {
            return false;
        }
        state.last_auto_retest = Some(now);
        true
    }

    /// Whether a lookup since the last call saw a resolver fail or fell back
    /// to the system resolver (cleared by the call).
    pub(crate) fn take_retest_wanted(&self) -> bool {
        std::mem::take(&mut self.lock().retest_wanted)
    }

    pub(crate) fn status(&self) -> pled_harness_types::NetworkStatus {
        let state = self.lock();
        let mut candidates: Vec<DnsCandidateStatus> = state
            .ranking
            .iter()
            .filter_map(|r| {
                let c = state.candidate(&r.id)?;
                Some(DnsCandidateStatus {
                    id: r.id.clone(),
                    name: c.name.clone(),
                    protocol: c.protocol,
                    latency_ms: r.latency_ms,
                    error: r.error.clone(),
                    intercepted: r.intercepted.clone(),
                })
            })
            .collect();
        let active = state
            .usable()
            .next()
            .and_then(|(_, r)| candidates.iter().find(|c| c.id == r.id).cloned());
        for refused in &state.refused {
            candidates.push(DnsCandidateStatus {
                id: format!("refused:{}", refused.name),
                name: refused.name.clone(),
                protocol: refused.protocol,
                latency_ms: None,
                error: Some(truncate(&refused.reason)),
                intercepted: None,
            });
        }
        candidates.truncate(MAX_STATUS_CANDIDATES);
        pled_harness_types::NetworkStatus {
            dns_mode: state.mode.unwrap_or(DnsMode::System),
            active: if state.fallback.is_some() {
                None
            } else {
                active
            },
            candidates,
            measuring: state.measuring,
            measured_at: state.measured_at,
            fallback_warning: state.fallback.clone(),
            http1_hosts: Vec::new(),
        }
    }
}

fn fallback_warning(state: &State) -> Option<String> {
    if state.mode.is_none_or(|m| m == DnsMode::System) {
        return None;
    }
    if state.candidates.is_empty() {
        return Some(
            "no usable encrypted resolver is configured; lookups use the system resolver"
                .to_string(),
        );
    }
    if state.ranking.is_empty() || state.usable().next().is_some() {
        // Not measured yet, or something answers.
        return None;
    }
    if state.ranking.iter().any(|r| r.intercepted.is_some()) {
        return Some(
            "every encrypted resolver failed and plain DNS is intercepted on this network; \
             lookups use the system resolver"
                .to_string(),
        );
    }
    Some("every encrypted resolver failed; lookups use the system resolver".to_string())
}

/// Run `selector`'s measurement in the background (no-op without a runtime).
pub(crate) fn spawn_retest<B: Backend>(selector: &Arc<Selector<B>>, now: i64) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let selector = Arc::clone(selector);
    handle.spawn(async move { selector.retest(now).await });
}

/// [`Selector::ensure_measured`] in the background (no-op without a runtime).
pub(crate) fn spawn_ensure<B: Backend>(selector: &Arc<Selector<B>>, now: i64) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let selector = Arc::clone(selector);
    handle.spawn(async move { selector.ensure_measured(now).await });
}

#[cfg(test)]
#[path = "selector_tests.rs"]
mod selector_tests;
