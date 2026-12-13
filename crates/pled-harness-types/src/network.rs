//! What the daemon's network autotune currently does (`Reply::NetworkStatus`,
//! `Event::NetworkStatus`): the resolver in use, the last measurement and the
//! hosts that were switched to HTTP/1.1.

use serde::{Deserialize, Serialize};

use crate::config::{DnsMode, DnsProtocol};

/// Most resolver candidates a status carries.
pub const MAX_STATUS_CANDIDATES: usize = 48;
/// Most HTTP/1.1-only hosts a status carries.
pub const MAX_STATUS_HTTP1_HOSTS: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetworkStatus {
    pub dns_mode: DnsMode,
    /// The resolver lookups go to; `None` = the system resolver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<DnsCandidateStatus>,
    /// Every candidate of the last measurement, fastest first, failed ones last.
    #[serde(default)]
    pub candidates: Vec<DnsCandidateStatus>,
    /// A measurement is running.
    #[serde(default)]
    pub measuring: bool,
    /// Unix seconds of the last finished measurement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_at: Option<i64>,
    /// Set while lookups fall back to the system resolver because every
    /// encrypted resolver failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_warning: Option<String>,
    /// Hosts remembered as HTTP/1.1-only after an HTTP/2 stall.
    #[serde(default)]
    pub http1_hosts: Vec<String>,
}

impl Default for NetworkStatus {
    fn default() -> Self {
        Self {
            dns_mode: DnsMode::System,
            active: None,
            candidates: Vec::new(),
            measuring: false,
            measured_at: None,
            fallback_warning: None,
            http1_hosts: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsCandidateStatus {
    /// `cloudflare/doh`, `custom:Home/dot`.
    pub id: String,
    /// Display name of the resolver.
    pub name: String,
    pub protocol: DnsProtocol,
    /// Measured lookup round trip over a warm connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why this plain-DNS candidate is not trusted: something on the network
    /// answers port 53 instead of the resolver. Never picked; its latency is
    /// the interceptor's, not the provider's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intercepted: Option<String>,
}
