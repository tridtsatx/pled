//! `[network.dns]` → the resolver candidates a measurement ranks.
//!
//! Every trusted resolver contributes two candidates (DoH and DoT): a network
//! that blocks port 853 still reaches DoH on 443, and the measurement picks
//! whichever is faster where both work.

use std::net::IpAddr;

use pled_harness_types::{
    DnsConfig, DnsMode, DnsProtocol, IpFamily, MAX_CUSTOM_DNS, MAX_DNS_IPS, TRUSTED_DNS,
    parse_dns_url,
};

/// One resolver over one transport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    /// `cloudflare/doh`, `custom:Home/dot`.
    pub id: String,
    pub name: String,
    pub protocol: DnsProtocol,
    /// TLS server name (DoH/DoT) or the IP literal (plain).
    pub host: String,
    pub port: u16,
    /// DoH query path; empty otherwise.
    pub path: String,
    /// Addresses of the resolver; empty = look `host` up through the system once.
    pub ips: Vec<IpAddr>,
}

impl Candidate {
    /// The built-in provider's plain resolver on port 53 (the only kind whose
    /// identity is known well enough to detect interception).
    pub(crate) fn is_trusted_plain(&self) -> bool {
        self.protocol == DnsProtocol::Plain && !self.id.starts_with("custom:")
    }

    /// The trusted-list id (`cloudflare` of `cloudflare/plain`).
    pub(crate) fn provider(&self) -> &str {
        self.id.split('/').next().unwrap_or(&self.id)
    }
}

/// A config entry that produced no candidate, for the status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    pub name: String,
    pub protocol: DnsProtocol,
    pub reason: String,
}

impl Refused {
    fn new(name: &str, protocol: DnsProtocol, reason: String) -> Self {
        Self {
            name: name.to_string(),
            protocol,
            reason,
        }
    }
}

/// The candidates of `dns` (empty in `system` mode) and the entries that were refused.
pub(crate) fn build(dns: &DnsConfig, family: IpFamily) -> (Vec<Candidate>, Vec<Refused>) {
    let mut out = Vec::new();
    let mut refused = Vec::new();
    if dns.mode == DnsMode::System {
        return (out, refused);
    }
    if dns.mode == DnsMode::Auto {
        for trusted in TRUSTED_DNS.iter().filter(|t| dns.trusted_enabled(t.id)) {
            let ips = filter_family(trusted.ips.iter().filter_map(|ip| ip.parse().ok()), family);
            if ips.is_empty() {
                refused.push(Refused::new(
                    trusted.name,
                    DnsProtocol::Doh,
                    no_family_reason(family),
                ));
                continue;
            }
            match parse_dns_url(trusted.doh) {
                Ok(doh) => out.push(Candidate {
                    id: format!("{}/doh", trusted.id),
                    name: trusted.name.to_string(),
                    protocol: DnsProtocol::Doh,
                    host: doh.host,
                    port: doh.port,
                    path: doh.path,
                    ips: ips.clone(),
                }),
                Err(err) => refused.push(Refused::new(trusted.name, DnsProtocol::Doh, err)),
            }
            out.push(Candidate {
                id: format!("{}/dot", trusted.id),
                name: trusted.name.to_string(),
                protocol: DnsProtocol::Dot,
                host: trusted.dot.to_string(),
                port: 853,
                path: String::new(),
                ips: ips.clone(),
            });
            // With encrypted-only off, the same provider's plain resolver on
            // port 53 competes too (same addresses as its DoH/DoT endpoints).
            if !dns.encrypted_only
                && let Some(first) = ips.first()
            {
                out.push(Candidate {
                    id: format!("{}/plain", trusted.id),
                    name: trusted.name.to_string(),
                    protocol: DnsProtocol::Plain,
                    host: first.to_string(),
                    port: 53,
                    path: String::new(),
                    ips,
                });
            }
        }
    }
    for server in dns.custom.iter().take(MAX_CUSTOM_DNS) {
        match custom_candidate(server, dns.encrypted_only, family) {
            Ok(mut candidate) => {
                // Two entries with one name stay two candidates.
                let base = candidate.id.clone();
                let mut n = 2;
                while out.iter().any(|c| c.id == candidate.id) {
                    candidate.id = format!("{base}#{n}");
                    n += 1;
                }
                out.push(candidate);
            }
            Err(reason) => {
                let protocol = parse_dns_url(&server.url)
                    .map(|e| e.protocol)
                    .unwrap_or(DnsProtocol::Plain);
                refused.push(Refused::new(&server.name, protocol, reason));
            }
        }
    }
    if dns.custom.len() > MAX_CUSTOM_DNS {
        refused.push(Refused::new(
            &format!(
                "{} more custom resolvers",
                dns.custom.len() - MAX_CUSTOM_DNS
            ),
            DnsProtocol::Plain,
            format!("only the first {MAX_CUSTOM_DNS} are used"),
        ));
    }
    (out, refused)
}

fn custom_candidate(
    server: &pled_harness_types::CustomDnsServer,
    encrypted_only: bool,
    family: IpFamily,
) -> Result<Candidate, String> {
    let endpoint = parse_dns_url(&server.url)?;
    if encrypted_only && !endpoint.protocol.is_encrypted() {
        return Err("plain DNS is refused while encrypted_only is on".to_string());
    }
    let mut ips = Vec::new();
    for raw in server.ips.iter().take(MAX_DNS_IPS) {
        let ip = raw
            .trim()
            .parse::<IpAddr>()
            .map_err(|_| format!("'{raw}' is not an IP address"))?;
        ips.push(ip);
    }
    if let Ok(ip) = endpoint.host.parse::<IpAddr>()
        && !ips.contains(&ip)
    {
        ips.push(ip);
    }
    let had_ips = !ips.is_empty();
    let ips = filter_family(ips, family);
    if had_ips && ips.is_empty() {
        return Err(no_family_reason(family));
    }
    let name = if server.name.trim().is_empty() {
        endpoint.host.clone()
    } else {
        server.name.trim().to_string()
    };
    Ok(Candidate {
        id: format!("custom:{name}/{}", endpoint.protocol.as_str()),
        name,
        protocol: endpoint.protocol,
        host: endpoint.host,
        port: endpoint.port,
        path: endpoint.path,
        ips,
    })
}

pub(crate) fn filter_family(
    ips: impl IntoIterator<Item = IpAddr>,
    family: IpFamily,
) -> Vec<IpAddr> {
    ips.into_iter()
        .filter(|ip| match family {
            IpFamily::Auto => true,
            IpFamily::V4 => ip.is_ipv4(),
            IpFamily::V6 => ip.is_ipv6(),
        })
        .collect()
}

fn no_family_reason(family: IpFamily) -> String {
    format!("no {} address", family.as_str())
}

/// Stable fingerprint of what a measurement depends on (FNV-1a, stable across
/// Rust releases), so a cached pick is reused only for the same candidates.
pub(crate) fn fingerprint(candidates: &[Candidate], family: IpFamily) -> String {
    // `detect=1`: picks cached before interception detection existed are stale.
    let mut text = format!("family={}\ndetect=1\n", family.as_str());
    for c in candidates {
        let ips: Vec<String> = c.ips.iter().map(ToString::to_string).collect();
        text.push_str(&format!(
            "{}|{}|{}|{}|{}|{}\n",
            c.id,
            c.protocol.as_str(),
            c.host,
            c.port,
            c.path,
            ips.join(",")
        ));
    }
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}
