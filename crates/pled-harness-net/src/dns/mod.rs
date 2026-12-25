//! Encrypted DNS for Pled Harness's own HTTP clients: a [`reqwest::dns::Resolve`]
//! that sends lookups to the fastest DoH/DoT resolver of `[network.dns]` (see
//! [`selector`]), keeps names only the local network knows on the system
//! resolver, and filters addresses by `[network] ip_family`.

mod candidates;
mod hickory_backend;
mod identity_wire;
mod intercept;
mod measurement;
mod pick_cache;
mod selector;

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use pled_harness_types::{IpFamily, NetworkConfig};

use hickory_backend::HickoryBackend;
use selector::Selector;

#[derive(Debug, thiserror::Error)]
#[error("dns lookup of {name} failed: {reason}")]
pub struct DnsError {
    name: String,
    reason: String,
}

/// Cheap to clone; every reqwest client built through `pled_harness_net` shares one.
#[derive(Clone)]
pub struct DnsResolver {
    selector: Arc<Selector<HickoryBackend>>,
    family: Arc<Mutex<IpFamily>>,
}

impl DnsResolver {
    /// A resolver that caches its measurement in `cache_path` and calls
    /// `on_change` whenever its status changes.
    pub(crate) fn new(
        cache_path: Option<std::path::PathBuf>,
        on_change: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            selector: Arc::new(Selector::new(HickoryBackend::new(), cache_path, on_change)),
            family: Arc::new(Mutex::new(IpFamily::Auto)),
        }
    }

    /// Apply `[network]`; measures in the background when the candidates
    /// changed and no fresh cached pick exists.
    pub(crate) fn configure(&self, config: &NetworkConfig) {
        *self.family.lock().unwrap_or_else(|p| p.into_inner()) = config.ip_family;
        let (candidates, refused) = candidates::build(&config.dns, config.ip_family);
        let fingerprint = candidates::fingerprint(&candidates, config.ip_family);
        // Set before `configure`: it drops the resolvers built for the old family.
        self.selector.backend().set_family(config.ip_family);
        let now = crate::unix_now();
        if self
            .selector
            .configure(config.dns.mode, candidates, refused, fingerprint, now)
        {
            selector::spawn_ensure(&self.selector, now);
        }
    }

    /// Measure again now (manual "Re-test"); `false` when there is nothing to measure.
    pub(crate) fn retest(&self) -> bool {
        let started = self.selector.begin_retest();
        if started {
            selector::spawn_retest(&self.selector, crate::unix_now());
        }
        started
    }

    /// A connection failed: re-measure, debounced.
    pub(crate) fn note_network_error(&self) {
        if self.selector.should_auto_retest(Instant::now()) && self.selector.begin_retest() {
            selector::spawn_retest(&self.selector, crate::unix_now());
        }
    }

    pub(crate) fn status(&self) -> pled_harness_types::NetworkStatus {
        self.selector.status()
    }

    fn family(&self) -> IpFamily {
        *self.family.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) async fn resolve_host(&self, host: &str) -> Result<Vec<IpAddr>, DnsError> {
        let fail = |reason: String| DnsError {
            name: host.to_string(),
            reason,
        };
        let found = if is_local_name(host) {
            hickory_backend::system_lookup(host).await
        } else {
            let found = self.selector.lookup(host, crate::unix_now()).await;
            if self.selector.take_retest_wanted() {
                // A resolver failed, or none is left: re-measure (debounced), so
                // the pick recovers once the encrypted resolvers answer again.
                self.note_network_error();
            }
            found
        }
        .map_err(fail)?;
        let family = self.family();
        let ips = candidates::filter_family(found, family);
        if ips.is_empty() {
            return Err(fail(format!("no {} address", family.as_str())));
        }
        Ok(ips)
    }
}

impl reqwest::dns::Resolve for DnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let this = self.clone();
        let host = name.as_str().to_string();
        Box::pin(async move {
            let ips = this
                .resolve_host(&host)
                .await
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error + Send + Sync>)?;
            let addrs: reqwest::dns::Addrs =
                Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

/// Names that never exist in public DNS (RFC 6761 `localhost`, RFC 6762
/// `.local`, RFC 8375 `.home.arpa`, ICANN's `.internal`, single labels): only
/// the system resolver can answer them.
pub(crate) fn is_local_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    !host.contains('.')
        || host == "localhost"
        || [".localhost", ".local", ".home.arpa", ".internal"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
}

#[cfg(test)]
#[path = "dns_tests.rs"]
mod dns_tests;
