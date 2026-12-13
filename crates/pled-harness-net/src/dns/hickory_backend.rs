//! The real [`Backend`]: hickory resolvers speaking DoH / DoT / plain DNS, and
//! the operating system's resolver (`getaddrinfo`) for the fallback.
//!
//! Cap: one resolver per candidate while a measurement runs, then only the
//! active one ([`Backend::retain`]); each keeps at most [`CACHE_ENTRIES`] answers.
//! An idle resolver holds its connection open but runs no timer.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hickory_resolver::TokioResolver;
use hickory_resolver::config::{
    ConnectionConfig, LookupIpStrategy, NameServerConfig, ResolveHosts, ResolverConfig,
};
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use pled_harness_types::{DnsProtocol, IpFamily};

use super::candidates::Candidate;
use super::identity_wire::{self, Identity};
use super::selector::{Backend, LookupError};

/// Per-query timeout of a resolver.
const QUERY_TIMEOUT: Duration = Duration::from_secs(3);
/// Answers each resolver caches (hickory's default is 8192).
const CACHE_ENTRIES: u64 = 256;
/// Probe names: the first lookup opens the connection, the second (a different
/// name, so it is not answered from the local cache) measures the round trip.
const PROBE_COLD: &str = "example.com.";
const PROBE_WARM: &str = "example.net.";

pub(crate) struct HickoryBackend {
    /// TLS settings for DoH/DoT (system roots); `Err` when no root loaded.
    tls: Result<rustls::ClientConfig, String>,
    family: Mutex<IpFamily>,
    resolvers: Mutex<HashMap<String, Arc<TokioResolver>>>,
}

impl HickoryBackend {
    pub(crate) fn new() -> Self {
        Self {
            tls: crate::tls::client_config(crate::tls::Alpn::Unset),
            family: Mutex::new(IpFamily::Auto),
            resolvers: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn set_family(&self, family: IpFamily) {
        *self.family.lock().unwrap_or_else(|p| p.into_inner()) = family;
    }

    fn family(&self) -> IpFamily {
        *self.family.lock().unwrap_or_else(|p| p.into_inner())
    }

    async fn resolver_for(&self, candidate: &Candidate) -> Result<Arc<TokioResolver>, String> {
        if let Some(found) = self
            .resolvers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&candidate.id)
        {
            return Ok(Arc::clone(found));
        }
        let ips = if candidate.ips.is_empty() {
            // Bootstrap: the resolver's own name through the system, once.
            let found = system_lookup(&candidate.host).await?;
            super::candidates::filter_family(found, self.family())
        } else {
            candidate.ips.clone()
        };
        if ips.is_empty() {
            return Err(format!("no address for {}", candidate.host));
        }
        let resolver = Arc::new(self.build(candidate, &ips)?);
        self.resolvers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(candidate.id.clone(), Arc::clone(&resolver));
        Ok(resolver)
    }

    fn build(&self, candidate: &Candidate, ips: &[IpAddr]) -> Result<TokioResolver, String> {
        let servers = ips
            .iter()
            .map(|ip| {
                let connections = match candidate.protocol {
                    DnsProtocol::Doh => vec![ConnectionConfig::https(
                        candidate.host.as_str().into(),
                        Some(candidate.path.as_str().into()),
                    )],
                    DnsProtocol::Dot => vec![ConnectionConfig::tls(candidate.host.as_str().into())],
                    DnsProtocol::Plain => vec![ConnectionConfig::udp(), ConnectionConfig::tcp()],
                };
                let connections = connections
                    .into_iter()
                    .map(|mut c| {
                        c.port = candidate.port;
                        c
                    })
                    .collect();
                NameServerConfig::new(*ip, true, connections)
            })
            .collect();
        let mut builder = TokioResolver::builder_with_config(
            ResolverConfig::from_name_servers(servers),
            TokioRuntimeProvider::default(),
        );
        let options = builder.options_mut();
        options.timeout = QUERY_TIMEOUT;
        options.attempts = 1;
        options.cache_size = CACHE_ENTRIES;
        options.use_hosts_file = ResolveHosts::Auto;
        options.ip_strategy = match self.family() {
            IpFamily::Auto => LookupIpStrategy::Ipv6AndIpv4,
            IpFamily::V4 => LookupIpStrategy::Ipv4Only,
            IpFamily::V6 => LookupIpStrategy::Ipv6Only,
        };
        if candidate.protocol.is_encrypted() {
            builder = builder.with_tls_config(self.tls.clone()?);
        }
        builder
            .build()
            .map_err(|err| format!("cannot set up {}: {err}", candidate.id))
    }
}

impl Backend for HickoryBackend {
    async fn probe(&self, candidate: &Candidate) -> Result<Duration, String> {
        let resolver = self.resolver_for(candidate).await?;
        resolver
            .lookup_ip(PROBE_COLD)
            .await
            .map_err(|err| err.to_string())?;
        let started = Instant::now();
        resolver
            .lookup_ip(PROBE_WARM)
            .await
            .map_err(|err| err.to_string())?;
        Ok(started.elapsed())
    }

    async fn identity(&self, candidate: &Candidate) -> Identity {
        let Some(ip) = candidate
            .host
            .parse::<IpAddr>()
            .ok()
            .or(candidate.ips.first().copied())
        else {
            return Identity::NoAnswer;
        };
        identity_wire::probe_identity(SocketAddr::new(ip, candidate.port)).await
    }

    async fn lookup(&self, candidate: &Candidate, name: &str) -> Result<Vec<IpAddr>, LookupError> {
        let resolver = self
            .resolver_for(candidate)
            .await
            .map_err(LookupError::Failed)?;
        let fqdn = if name.ends_with('.') {
            name.to_string()
        } else {
            format!("{name}.")
        };
        match resolver.lookup_ip(fqdn.as_str()).await {
            Ok(found) => Ok(found.iter().collect()),
            Err(err) if err.is_no_records_found() => Err(LookupError::NoRecords),
            Err(err) => Err(LookupError::Failed(err.to_string())),
        }
    }

    async fn system_lookup(&self, name: &str) -> Result<Vec<IpAddr>, String> {
        system_lookup(name).await
    }

    fn retain(&self, keep: Option<&str>) {
        self.resolvers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|id, _| Some(id.as_str()) == keep);
    }
}

/// `getaddrinfo` on the blocking pool, like reqwest's default resolver.
pub(crate) async fn system_lookup(name: &str) -> Result<Vec<IpAddr>, String> {
    let found = tokio::net::lookup_host((name, 0))
        .await
        .map_err(|err| format!("{name}: {err}"))?;
    let mut ips: Vec<IpAddr> = Vec::new();
    for addr in found {
        if !ips.contains(&addr.ip()) {
            ips.push(addr.ip());
        }
    }
    Ok(ips)
}
