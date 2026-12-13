//! `[network]`: how Pled Harness's own HTTP clients (providers, sign-in, catalogs, web
//! tools) resolve names and reach hosts. Commands the agent runs are not affected.
//!
//! ```toml
//! [network]
//! ip_family = "auto"          # auto (happy eyeballs) | v4 | v6
//!
//! [network.dns]
//! mode = "auto"               # auto | system | custom
//! encrypted_only = true       # plain `udp://` servers are refused
//! disabled = ["adguard"]      # trusted resolvers switched off
//!
//! [[network.dns.custom]]
//! name = "Home"
//! url = "https://dns.home.example/dns-query"   # or tls://host[:port], udp://ip[:port]
//! ips = ["192.0.2.53"]        # bootstrap addresses of the resolver itself
//!
//! [network.autotune]
//! http1_fallback = true       # a host whose HTTP/2 streams stall is remembered as HTTP/1.1-only
//! prewarm = true              # open the provider connection when a session opens
//! ```

use serde::{Deserialize, Serialize};

/// Most `[[network.dns.custom]]` entries used; later ones are ignored.
pub const MAX_CUSTOM_DNS: usize = 16;
/// Most bootstrap addresses used per resolver.
pub const MAX_DNS_IPS: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub dns: DnsConfig,
    pub ip_family: IpFamily,
    pub autotune: AutotuneConfig,
}

/// Which resolvers Pled Harness's HTTP clients use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DnsMode {
    /// The fastest of the enabled trusted resolvers and the custom ones.
    #[default]
    Auto,
    /// The operating system's resolver, as before encrypted DNS existed.
    System,
    /// Only the `[[network.dns.custom]]` entries (fastest first).
    Custom,
}

impl DnsMode {
    pub const OPTIONS: &'static [&'static str] = &["auto", "system", "custom"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::System => "system",
            Self::Custom => "custom",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "auto" => Some(Self::Auto),
            "system" => Some(Self::System),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Address family of outgoing connections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IpFamily {
    /// Both families; the connector races them (happy eyeballs, 300 ms head start).
    #[default]
    Auto,
    V4,
    V6,
}

impl IpFamily {
    pub const OPTIONS: &'static [&'static str] = &["auto", "v4", "v6"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::V4 => "v4",
            Self::V6 => "v6",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "auto" => Some(Self::Auto),
            "v4" => Some(Self::V4),
            "v6" => Some(Self::V6),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DnsConfig {
    pub mode: DnsMode,
    /// Only DoH/DoT. Off: the trusted providers also compete over plain DNS (port 53) and plain custom resolvers are allowed.
    pub encrypted_only: bool,
    /// Ids from [`TRUSTED_DNS`] the user switched off.
    pub disabled: Vec<String>,
    pub custom: Vec<CustomDnsServer>,
}

impl Default for DnsConfig {
    fn default() -> Self {
        Self {
            mode: DnsMode::Auto,
            encrypted_only: true,
            disabled: Vec::new(),
            custom: Vec::new(),
        }
    }
}

impl DnsConfig {
    /// Whether the trusted resolver `id` takes part in `auto` mode.
    pub fn trusted_enabled(&self, id: &str) -> bool {
        !self.disabled.iter().any(|d| d == id)
    }
}

/// A user-added resolver.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomDnsServer {
    pub name: String,
    /// `https://host/path` (DoH), `tls://host[:port]` (DoT) or `udp://ip[:port]`.
    pub url: String,
    /// Addresses of the resolver itself. Empty for a DoH/DoT host name means
    /// the system resolver looks it up once (bootstrap).
    #[serde(default)]
    pub ips: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutotuneConfig {
    /// Remember a host whose HTTP/2 stream stalled as HTTP/1.1-only (24 h) and
    /// retry the request over HTTP/1.1.
    pub http1_fallback: bool,
    /// Open the connection to a session's provider when the session opens.
    pub prewarm: bool,
}

impl Default for AutotuneConfig {
    fn default() -> Self {
        Self {
            http1_fallback: true,
            prewarm: true,
        }
    }
}

/// Transport of one resolver.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DnsProtocol {
    /// DNS over HTTPS (RFC 8484).
    Doh,
    /// DNS over TLS (RFC 7858).
    Dot,
    /// Unencrypted UDP with TCP fallback.
    Plain,
}

impl DnsProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Doh => "doh",
            Self::Dot => "dot",
            Self::Plain => "plain",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Doh => "DoH",
            Self::Dot => "DoT",
            Self::Plain => "plain DNS",
        }
    }

    pub fn is_encrypted(self) -> bool {
        match self {
            Self::Doh | Self::Dot => true,
            Self::Plain => false,
        }
    }
}

/// A parsed resolver URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DnsEndpoint {
    pub protocol: DnsProtocol,
    /// TLS server name (DoH/DoT) or the IP literal (plain).
    pub host: String,
    pub port: u16,
    /// DoH query path (`/dns-query`); empty for DoT and plain.
    pub path: String,
}

impl DnsEndpoint {
    /// Whether `host` is an IP literal (no bootstrap lookup needed).
    pub fn host_is_ip(&self) -> bool {
        self.host.parse::<std::net::IpAddr>().is_ok()
    }
}

/// Parse `https://host[:port]/path`, `tls://host[:port]` or `udp://ip[:port]`.
pub fn parse_dns_url(raw: &str) -> Result<DnsEndpoint, String> {
    let raw = raw.trim();
    let (scheme, rest) = raw
        .split_once("://")
        .ok_or_else(|| format!("'{raw}' has no scheme (https://, tls:// or udp://)"))?;
    let (protocol, default_port) = match scheme.to_ascii_lowercase().as_str() {
        "https" => (DnsProtocol::Doh, 443),
        "tls" => (DnsProtocol::Dot, 853),
        "udp" => (DnsProtocol::Plain, 53),
        other => return Err(format!("unsupported scheme '{other}' (https, tls or udp)")),
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    if protocol != DnsProtocol::Doh && !path.trim_matches('/').is_empty() {
        return Err(format!("a {} resolver takes no path", protocol.label()));
    }
    let (host, port) = split_host_port(authority)?;
    let port = port.unwrap_or(default_port);
    if protocol == DnsProtocol::Plain && host.parse::<std::net::IpAddr>().is_err() {
        return Err("a plain resolver must be an IP address".to_string());
    }
    let path = match protocol {
        DnsProtocol::Doh if path.is_empty() || path == "/" => "/dns-query".to_string(),
        DnsProtocol::Doh => path.to_string(),
        DnsProtocol::Dot | DnsProtocol::Plain => String::new(),
    };
    Ok(DnsEndpoint {
        protocol,
        host,
        port,
        path,
    })
}

fn split_host_port(authority: &str) -> Result<(String, Option<u16>), String> {
    if authority.is_empty() {
        return Err("missing host".to_string());
    }
    if authority.contains('@') {
        return Err("credentials are not allowed in a resolver URL".to_string());
    }
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or_else(|| "unclosed '[' in IPv6 address".to_string())?;
        let port = match after {
            "" => None,
            _ => Some(
                after
                    .strip_prefix(':')
                    .ok_or_else(|| format!("unexpected '{after}' after the address"))?,
            ),
        };
        (host, port)
    } else if authority.matches(':').count() > 1 {
        // A bare IPv6 literal without a port.
        (authority, None)
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let port = port
        .map(|p| p.parse::<u16>().map_err(|_| format!("invalid port '{p}'")))
        .transpose()?;
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return Err(format!("invalid host '{host}'"));
    }
    Ok((host.to_ascii_lowercase(), port))
}

/// One resolver of the built-in trusted list. Each speaks DoH and DoT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustedDns {
    pub id: &'static str,
    pub name: &'static str,
    pub doh: &'static str,
    /// DoT server name (TLS certificate name).
    pub dot: &'static str,
    pub ips: &'static [&'static str],
}

/// Unfiltered public resolvers (no ad blocking: an API host must never vanish).
pub const TRUSTED_DNS: &[TrustedDns] = &[
    TrustedDns {
        id: "cloudflare",
        name: "Cloudflare",
        doh: "https://cloudflare-dns.com/dns-query",
        dot: "one.one.one.one",
        ips: &[
            "1.1.1.1",
            "1.0.0.1",
            "2606:4700:4700::1111",
            "2606:4700:4700::1001",
        ],
    },
    TrustedDns {
        id: "google",
        name: "Google",
        doh: "https://dns.google/dns-query",
        dot: "dns.google",
        ips: &[
            "8.8.8.8",
            "8.8.4.4",
            "2001:4860:4860::8888",
            "2001:4860:4860::8844",
        ],
    },
    TrustedDns {
        id: "quad9",
        name: "Quad9",
        doh: "https://dns.quad9.net/dns-query",
        dot: "dns.quad9.net",
        ips: &["9.9.9.9", "149.112.112.112", "2620:fe::fe", "2620:fe::9"],
    },
    TrustedDns {
        id: "adguard",
        name: "AdGuard (unfiltered)",
        doh: "https://unfiltered.adguard-dns.com/dns-query",
        dot: "unfiltered.adguard-dns.com",
        ips: &[
            "94.140.14.140",
            "94.140.14.141",
            "2a10:50c0::1:ff",
            "2a10:50c0::2:ff",
        ],
    },
    TrustedDns {
        id: "nextdns",
        name: "NextDNS",
        doh: "https://dns.nextdns.io/dns-query",
        dot: "dns.nextdns.io",
        ips: &["45.90.28.0", "45.90.30.0", "2a07:a8c0::", "2a07:a8c1::"],
    },
];

/// The trusted resolver `id`.
pub fn find_trusted_dns(id: &str) -> Option<&'static TrustedDns> {
    TRUSTED_DNS.iter().find(|t| t.id == id)
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod network_tests;
