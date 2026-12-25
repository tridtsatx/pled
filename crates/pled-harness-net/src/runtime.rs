//! The process-wide network policy the daemon installs once: the encrypted DNS
//! resolver every client built here uses, the HTTP/1.1 host memory, the
//! pre-warm switch, and a change signal for the status the clients show.
//!
//! A process that never calls [`install`] (CLI, GUI, tests) keeps the system
//! resolver and HTTP/2 everywhere: every function here is then a no-op.

use std::path::PathBuf;
use std::sync::OnceLock;

use pled_harness_types::{NetworkConfig, NetworkStatus};
use tokio::sync::watch;

use crate::dns::DnsResolver;

struct Runtime {
    resolver: DnsResolver,
    changed: watch::Sender<u64>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// Where the network state lives (`pled_harness_config::Paths::dns_pick_file` /
/// `http1_hosts_file`).
#[derive(Clone, Debug)]
pub struct NetworkPaths {
    pub dns_pick: PathBuf,
    pub http1_hosts: PathBuf,
}

/// Install the policy from `config` (daemon start; must run inside a tokio
/// runtime for the background measurement). A second call only reapplies the
/// config. Never blocks on the network.
pub fn install(config: &NetworkConfig, paths: NetworkPaths) {
    if RUNTIME.get().is_some() {
        apply_config(config);
        return;
    }
    crate::http1_hosts::init(paths.http1_hosts);
    let (changed, _) = watch::channel(0);
    let runtime = RUNTIME.get_or_init(|| Runtime {
        resolver: DnsResolver::new(Some(paths.dns_pick), Box::new(notify_changed)),
        changed,
    });
    apply_to(runtime, config);
}

/// Reapply `config` after a config change; unchanged parts keep their state.
pub fn apply_config(config: &NetworkConfig) {
    if let Some(runtime) = RUNTIME.get() {
        apply_to(runtime, config);
    }
}

fn apply_to(runtime: &Runtime, config: &NetworkConfig) {
    crate::http1_hosts::set_enabled(config.autotune.http1_fallback);
    crate::client::set_prewarm_enabled(config.autotune.prewarm);
    runtime.resolver.configure(config);
}

/// The resolver for clients built now (`None` before [`install`]).
pub(crate) fn dns_resolver() -> Option<DnsResolver> {
    RUNTIME.get().map(|runtime| runtime.resolver.clone())
}

/// Resolve `host` through the installed encrypted DNS resolver (respecting
/// `[network.dns]` and `[network] ip_family`), or the system resolver before
/// [`install`] has been called. IP literals (including bracketed IPv6 like
/// `[::1]`) are returned directly without a lookup.
pub async fn resolve_host(host: &str) -> Result<Vec<std::net::IpAddr>, String> {
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return Ok(vec![ip]);
    }
    if let Some(resolver) = dns_resolver() {
        return resolver.resolve_host(bare).await.map_err(|e| e.to_string());
    }
    let addrs = tokio::net::lookup_host((bare, 0))
        .await
        .map_err(|err| format!("dns lookup of {bare} failed: {err}"))?;
    let mut ips = Vec::new();
    for addr in addrs {
        let ip = addr.ip();
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    if ips.is_empty() {
        return Err(format!("dns lookup of {bare} returned no addresses"));
    }
    Ok(ips)
}

/// The current status; the system-resolver default before [`install`].
pub fn status() -> NetworkStatus {
    let mut status = RUNTIME
        .get()
        .map(|runtime| runtime.resolver.status())
        .unwrap_or_default();
    status.http1_hosts = crate::http1_hosts::list();
    status
        .http1_hosts
        .truncate(pled_harness_types::network::MAX_STATUS_HTTP1_HOSTS);
    status
}

/// Measure the resolvers again now; returns the status with `measuring` set
/// when a measurement starts.
pub fn retest() -> NetworkStatus {
    if let Some(runtime) = RUNTIME.get()
        && runtime.resolver.retest()
    {
        notify_changed();
    }
    status()
}

/// A request failed to connect or timed out: the resolver pick may be stale.
/// Re-measures at most once per two minutes.
pub fn note_network_error() {
    if let Some(runtime) = RUNTIME.get() {
        runtime.resolver.note_network_error();
    }
}

/// A signal that fires whenever [`status`] may have changed (`None` before
/// [`install`]). Awaiting it costs nothing while nothing changes.
pub fn subscribe() -> Option<watch::Receiver<u64>> {
    RUNTIME.get().map(|runtime| runtime.changed.subscribe())
}

pub(crate) fn notify_changed() {
    if let Some(runtime) = RUNTIME.get() {
        runtime.changed.send_modify(|n| *n = n.wrapping_add(1));
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use super::resolve_host;

    #[tokio::test]
    async fn resolve_host_handles_ip_literals_and_unresolvable_names() {
        assert_eq!(
            resolve_host("127.0.0.1").await.unwrap(),
            vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]
        );
        assert_eq!(
            resolve_host("[::1]").await.unwrap(),
            vec![IpAddr::V6(Ipv6Addr::LOCALHOST)]
        );
        let err = resolve_host("nonexistent.invalid").await.unwrap_err();
        assert!(
            err.contains("dns lookup of nonexistent.invalid failed"),
            "unexpected error: {err}"
        );
    }
}
