//! Pure helpers behind Settings › Network: the TOML values written for the
//! resolver lists, validation of a new custom resolver, and the status lines.

use std::net::IpAddr;

use pled_harness_config::toml;
use pled_harness_i18n::t;
use pled_harness_types::{
    CustomDnsServer, DnsCandidateStatus, MAX_CUSTOM_DNS, MAX_DNS_IPS, NetworkStatus, parse_dns_url,
};

/// Config key of the trusted resolvers switched off.
pub const DNS_DISABLED_KEY: &str = "network.dns.disabled";
/// Config key of the user-added resolvers.
pub const DNS_CUSTOM_KEY: &str = "network.dns.custom";

/// `disabled` after switching the trusted resolver `id` on or off.
pub fn toggle_trusted(disabled: &[String], id: &str, enabled: bool) -> Vec<String> {
    let mut out: Vec<String> = disabled.iter().filter(|d| *d != id).cloned().collect();
    if !enabled {
        out.push(id.to_owned());
    }
    out
}

/// Value written for `network.dns.disabled`; `None` = remove the key.
pub fn disabled_value(disabled: &[String]) -> Option<toml::Value> {
    if disabled.is_empty() {
        return None;
    }
    Some(toml::Value::Array(
        disabled
            .iter()
            .map(|id| toml::Value::String(id.clone()))
            .collect(),
    ))
}

/// Value written for `network.dns.custom`; `None` = remove the key.
pub fn custom_value(custom: &[CustomDnsServer]) -> Option<toml::Value> {
    if custom.is_empty() {
        return None;
    }
    let entries = custom
        .iter()
        .map(|server| {
            let mut table = toml::map::Map::new();
            table.insert("name".to_owned(), toml::Value::String(server.name.clone()));
            table.insert("url".to_owned(), toml::Value::String(server.url.clone()));
            if !server.ips.is_empty() {
                table.insert(
                    "ips".to_owned(),
                    toml::Value::Array(
                        server
                            .ips
                            .iter()
                            .map(|ip| toml::Value::String(ip.clone()))
                            .collect(),
                    ),
                );
            }
            toml::Value::Table(table)
        })
        .collect();
    Some(toml::Value::Array(entries))
}

/// Validates the "Add resolver" form against the existing list.
pub fn validate_custom_entry(
    name: &str,
    url: &str,
    ips_raw: &str,
    existing: &[CustomDnsServer],
    encrypted_only: bool,
) -> Result<CustomDnsServer, String> {
    if existing.len() >= MAX_CUSTOM_DNS {
        return Err(t!(
            "settings-network-validate-max-resolvers",
            max = MAX_CUSTOM_DNS
        ));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(t!("settings-network-validate-name-required"));
    }
    if existing.iter().any(|s| s.name.eq_ignore_ascii_case(name)) {
        return Err(t!("settings-network-validate-name-exists", name = name));
    }
    let url = url.trim();
    let endpoint = parse_dns_url(url)?;
    if encrypted_only && !endpoint.protocol.is_encrypted() {
        return Err(t!("settings-network-validate-plain-refused"));
    }
    let ips = ips_raw
        .split(',')
        .map(str::trim)
        .filter(|ip| !ip.is_empty())
        .map(|ip| {
            ip.parse::<IpAddr>()
                .map(|addr| addr.to_string())
                .map_err(|_| t!("settings-network-validate-bad-ip", ip = ip))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if ips.len() > MAX_DNS_IPS {
        return Err(t!("settings-network-validate-max-ips", max = MAX_DNS_IPS));
    }
    Ok(CustomDnsServer {
        name: name.to_owned(),
        url: url.to_owned(),
        ips,
    })
}

/// `"12 ms"`, or a dash when nothing was measured.
pub fn latency_label(latency_ms: Option<u32>) -> String {
    match latency_ms {
        Some(ms) => format!("{ms} ms"),
        None => "—".to_owned(),
    }
}

/// The resolver in use: `Cloudflare · DoH · 12 ms` or `System resolver`.
pub fn pick_line(status: &NetworkStatus) -> String {
    match &status.active {
        Some(active) if active.intercepted.is_none() => {
            let mut line = format!("{} · {}", active.name, active.protocol.label());
            if let Some(ms) = active.latency_ms {
                line.push_str(&format!(" · {ms} ms"));
            }
            line
        }
        Some(_) | None => t!("settings-network-system-resolver"),
    }
}

/// `Measuring…`, `Measured 3 min ago` or `Not measured yet`.
pub fn measured_line(status: &NetworkStatus, now_unix: i64) -> String {
    if status.measuring {
        return t!("settings-network-measuring");
    }
    match status.measured_at {
        Some(at) => t!("settings-network-measured", ago = age_label(now_unix - at)),
        None => t!("settings-network-not-measured"),
    }
}

fn age_label(secs: i64) -> String {
    match secs {
        ..60 => t!("common-ago-now"),
        60..3600 => t!("common-ago-minutes", count = secs / 60),
        3600..86400 => t!("common-ago-hours", count = secs / 3600),
        _ => t!("common-ago-days", count = secs / 86400),
    }
}

/// Right-hand detail of a candidate row: its latency, why it failed, or why
/// it is not trusted (plain DNS intercepted on the network).
pub fn candidate_detail(candidate: &DnsCandidateStatus) -> String {
    match (&candidate.error, &candidate.intercepted) {
        (Some(error), _) => t!("settings-network-detail-failed", error = error),
        (None, Some(reason)) => t!("settings-network-detail-intercepted", reason = reason),
        (None, None) => latency_label(candidate.latency_ms),
    }
}

/// Failed and intercepted rows are dimmed: neither can be picked.
pub fn candidate_dimmed(candidate: &DnsCandidateStatus) -> bool {
    candidate.error.is_some() || candidate.intercepted.is_some()
}
