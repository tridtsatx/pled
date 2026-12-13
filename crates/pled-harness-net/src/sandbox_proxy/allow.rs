//! Host allowlist of the sandbox proxy.

use std::collections::HashSet;
use std::io;

use pled_harness_types::config::sandbox_config::{valid_host, validate_domain};

/// Hosts a sandboxed command may reach, and on which ports.
///
/// Entries are `example.com` (that host only) or `*.example.com` (any
/// subdomain at any depth, **not** `example.com` itself). Matching is
/// case-insensitive and ignores a trailing dot. Invalid patterns reject the list.
#[derive(Clone, Debug)]
pub struct Allowlist {
    exact: HashSet<String>,
    /// `.example.com`, with the leading dot.
    suffixes: Vec<String>,
    ports: Vec<u16>,
}

impl Allowlist {
    pub fn new(hosts: &[String], ports: &[u16]) -> io::Result<Self> {
        let mut exact = HashSet::new();
        let mut suffixes = Vec::new();
        for raw in hosts {
            let mut host = validate_domain(raw).map_err(|reason| {
                io::Error::new(io::ErrorKind::InvalidInput, format!("{raw:?}: {reason}"))
            })?;
            if host.starts_with("*.") {
                host.remove(0);
                suffixes.push(host);
            } else {
                exact.insert(host);
            }
        }
        Ok(Self {
            exact,
            suffixes,
            ports: ports.to_vec(),
        })
    }

    pub fn allows(&self, host: &str, port: u16) -> bool {
        let host = host.strip_suffix('.').unwrap_or(host);
        if !self.ports.contains(&port) || !valid_host(host) {
            return false;
        }
        let host = host.to_ascii_lowercase();
        self.exact.contains(&host)
            || (host.parse::<std::net::Ipv4Addr>().is_err()
                && self.suffixes.iter().any(|suffix| host.ends_with(suffix)))
    }
}

/// Lowercase, without brackets of an IPv6 literal or a trailing dot.
pub(crate) fn normalize(host: &str) -> String {
    host.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}
