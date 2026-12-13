//! Hosts whose HTTP/2 streams stalled, remembered as HTTP/1.1-only for a day.
//!
//! Cap: [`MAX_HOSTS`] entries; the one that expires first is evicted. Invalidation:
//! each entry expires [`HTTP1_TTL`] after it was noted (checked on read, no timer).
//! Owner: the process-wide [`global`] instance; the file is rewritten on change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// How long a stalled host stays on HTTP/1.1.
pub const HTTP1_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// Most hosts remembered.
pub const MAX_HOSTS: usize = 64;
/// A state file larger than this is ignored (it was not written by us).
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// Longest host name kept (DNS names are at most 253 bytes).
const MAX_HOST_LEN: usize = 253;

#[derive(Debug, Default, Serialize, Deserialize)]
struct FileShape {
    /// host → unix seconds until which it stays on HTTP/1.1.
    hosts: BTreeMap<String, i64>,
}

/// The in-memory set plus the file it persists to.
#[derive(Debug, Default)]
pub struct Http1Hosts {
    hosts: BTreeMap<String, i64>,
    path: Option<PathBuf>,
}

impl Http1Hosts {
    /// Load from `path` (missing, oversized or corrupt file = empty), dropping
    /// entries that expired before `now`.
    pub fn load(path: PathBuf, now: i64) -> Self {
        let hosts = read_file(&path)
            .map(|shape| shape.hosts)
            .unwrap_or_default()
            .into_iter()
            .filter(|(host, until)| *until > now && valid_host(host))
            .collect::<BTreeMap<_, _>>();
        let mut this = Self {
            hosts,
            path: Some(path),
        };
        this.enforce_cap();
        this
    }

    /// Remember `host` as HTTP/1.1-only until `now + HTTP1_TTL`. Returns whether
    /// it was new (not already remembered).
    pub fn note(&mut self, host: &str, now: i64) -> bool {
        let host = host.to_ascii_lowercase();
        if !valid_host(&host) {
            return false;
        }
        let until = now.saturating_add(HTTP1_TTL.as_secs() as i64);
        let fresh = !self.contains(&host, now);
        self.hosts.insert(host, until);
        self.hosts.retain(|_, expiry| *expiry > now);
        self.enforce_cap();
        self.save();
        fresh
    }

    pub fn contains(&self, host: &str, now: i64) -> bool {
        self.hosts
            .get(&host.to_ascii_lowercase())
            .is_some_and(|until| *until > now)
    }

    /// Live hosts, alphabetical.
    pub fn list(&self, now: i64) -> Vec<String> {
        self.hosts
            .iter()
            .filter(|(_, until)| **until > now)
            .map(|(host, _)| host.clone())
            .collect()
    }

    fn enforce_cap(&mut self) {
        while self.hosts.len() > MAX_HOSTS {
            let Some(first) = self
                .hosts
                .iter()
                .min_by_key(|(_, until)| **until)
                .map(|(host, _)| host.clone())
            else {
                break;
            };
            self.hosts.remove(&first);
        }
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let shape = FileShape {
            hosts: self.hosts.clone(),
        };
        if let Err(err) = crate::state_file::write_json(path, &shape) {
            log::warn!("cannot save {}: {err}", path.display());
        }
    }
}

fn valid_host(host: &str) -> bool {
    !host.is_empty() && host.len() <= MAX_HOST_LEN && !host.chars().any(char::is_whitespace)
}

fn read_file(path: &Path) -> Option<FileShape> {
    crate::state_file::read_json(path, MAX_FILE_BYTES)
}

struct Global {
    hosts: Mutex<Http1Hosts>,
    enabled: AtomicBool,
}

fn global() -> &'static Global {
    static GLOBAL: std::sync::OnceLock<Global> = std::sync::OnceLock::new();
    GLOBAL.get_or_init(|| Global {
        hosts: Mutex::new(Http1Hosts::default()),
        enabled: AtomicBool::new(true),
    })
}

fn lock() -> std::sync::MutexGuard<'static, Http1Hosts> {
    global().hosts.lock().unwrap_or_else(|p| p.into_inner())
}

/// Load the remembered hosts from `path` (daemon start).
pub(crate) fn init(path: PathBuf) {
    *lock() = Http1Hosts::load(path, crate::unix_now());
}

pub(crate) fn set_enabled(enabled: bool) {
    global().enabled.store(enabled, Ordering::Relaxed);
}

/// Whether requests to `host` should go over HTTP/1.1.
pub fn prefers_http1(host: &str) -> bool {
    global().enabled.load(Ordering::Relaxed) && lock().contains(host, crate::unix_now())
}

/// An HTTP/2 stream from `host` stalled: switch the host to HTTP/1.1.
pub fn note_http2_stall(host: &str) {
    if !global().enabled.load(Ordering::Relaxed) {
        return;
    }
    if lock().note(host, crate::unix_now()) {
        log::warn!(
            "HTTP/2 stream from {host} stalled; using HTTP/1.1 for it for the next {} h",
            HTTP1_TTL.as_secs() / 3600
        );
        crate::runtime::notify_changed();
    }
}

pub(crate) fn list() -> Vec<String> {
    lock().list(crate::unix_now())
}

/// Watches one response for an HTTP/2 stall: capture it when the response
/// arrives, call [`StallWatch::stalled`] when its body went silent past the
/// idle timeout. Holds only the host and the negotiated version.
#[derive(Clone, Debug, Default)]
pub struct StallWatch {
    host: Option<String>,
    http2: bool,
}

impl StallWatch {
    pub fn new(response: &reqwest::Response) -> Self {
        Self {
            host: response.url().host_str().map(str::to_ascii_lowercase),
            http2: response.version() == reqwest::Version::HTTP_2,
        }
    }

    /// The body stalled. Only an HTTP/2 response switches its host: an
    /// HTTP/1.1 stall has nothing to fall back to.
    pub fn stalled(&self) {
        if self.http2
            && let Some(host) = &self.host
        {
            note_http2_stall(host);
        }
    }
}

#[cfg(test)]
#[path = "http1_hosts_tests.rs"]
mod http1_hosts_tests;
