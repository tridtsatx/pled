//! Client address behind a reverse proxy. `X-Forwarded-For` is attacker-controlled unless the
//! peer that delivered it is our own proxy, so it is believed only for configured peers, and
//! then only its right-most entry (the one that proxy appended itself).

use std::net::IpAddr;

use axum::http::HeaderMap;

/// Extracts the right-most `X-Forwarded-For` header line (the one appended by the closest proxy).
pub(crate) fn forwarded_for(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
}

/// Groups IPv6 addresses by their `/64` prefix so rotating interface identifiers cannot bypass
/// per-address limits; IPv4-mapped IPv6 addresses unwrap to their IPv4 peer.
pub(crate) fn rate_limit_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                IpAddr::V4(v4)
            } else {
                IpAddr::V6((u128::from(v6) & !((1u128 << 64) - 1)).into())
            }
        }
        v4 => v4,
    }
}

#[derive(Clone, Debug, Default)]
pub struct TrustedProxies(Vec<(IpAddr, u8)>);

impl TrustedProxies {
    pub fn none() -> Self {
        Self::default()
    }

    /// Parses `ip` or `ip/prefix` entries; the error is the offending entry.
    pub fn parse(items: &[&str]) -> Result<Self, String> {
        let mut nets = Vec::new();
        for item in items {
            let (addr, bits) = match item.split_once('/') {
                Some((a, p)) => (a, Some(p)),
                None => (*item, None),
            };
            let ip: IpAddr = addr.trim().parse().map_err(|_| (*item).to_owned())?;
            let max = if ip.is_ipv4() { 32 } else { 128 };
            let prefix = match bits {
                Some(p) => p
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|p| *p <= max)
                    .ok_or_else(|| (*item).to_owned())?,
                None => max,
            };
            nets.push((ip, prefix));
        }
        Ok(Self(nets))
    }

    fn trusts(&self, peer: IpAddr) -> bool {
        self.0
            .iter()
            .any(|(net, prefix)| in_net(*net, *prefix, peer))
    }

    /// The client address: the socket peer, or the last `X-Forwarded-For` entry when the peer is
    /// a trusted proxy and the header parses.
    pub fn client_ip(&self, peer: IpAddr, forwarded_for: Option<&str>) -> IpAddr {
        if self.trusts(peer)
            && let Some(ip) = forwarded_for
                .and_then(|h| h.rsplit(',').next())
                .and_then(|s| s.trim().parse().ok())
        {
            return ip;
        }
        peer
    }
}

fn in_net(net: IpAddr, prefix: u8, ip: IpAddr) -> bool {
    fn bits(ip: IpAddr) -> (u128, u32) {
        match ip {
            IpAddr::V4(v) => (u128::from(u32::from(v)), 32),
            IpAddr::V6(v) => (u128::from(v), 128),
        }
    }
    let (n, nw) = bits(net);
    let (i, iw) = bits(ip);
    if nw != iw {
        return false;
    }
    let shift = nw - u32::from(prefix);
    shift >= nw || (n >> shift) == (i >> shift)
}

#[cfg(test)]
#[path = "proxy_tests.rs"]
mod proxy_tests;
