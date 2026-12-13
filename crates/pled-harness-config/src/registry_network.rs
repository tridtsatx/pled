//! `[network]` rows of the settings registry. The trusted-resolver switches
//! (`network.dns.disabled`) and the custom resolver list (`network.dns.custom`)
//! are lists, edited by the GUI's Network page and config.toml (see `SKIP_LIST`).

use pled_harness_types::{Config, DnsMode, IpFamily};

use super::{ApplyMode, Clients, SettingEntry, SettingKind};

/// Every network row, in registry order.
pub(super) const ENTRIES: [SettingEntry; 5] = [
    SettingEntry {
        dotted_key: "network.dns.mode",
        label: "DNS Resolver",
        description: "How Pled Harness's own connections resolve host names: auto (fastest encrypted resolver), system, or custom (your resolvers only)\nShell commands the agent runs keep using the system resolver. When every encrypted resolver fails, lookups fall back to the system one and a warning is shown.",
        section: "network",
        default_value: "auto",
        kind: SettingKind::Enum {
            options: DnsMode::OPTIONS,
        },
        apply: ApplyMode::Immediate,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "network.dns.encrypted_only",
        label: "Encrypted DNS Only",
        description: "Only DNS over HTTPS and DNS over TLS are used; off also measures the trusted providers' plain DNS (port 53) and allows plain custom resolvers",
        section: "network",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::Immediate,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "network.ip_family",
        label: "IP Family",
        description: "Address family of Pled Harness's connections: auto races IPv6 and IPv4 (happy eyeballs), v4 or v6 forces one",
        section: "network",
        default_value: "auto",
        kind: SettingKind::Enum {
            options: IpFamily::OPTIONS,
        },
        apply: ApplyMode::Immediate,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "network.autotune.http1_fallback",
        label: "HTTP/1.1 Fallback",
        description: "Remember a host whose HTTP/2 stream stalled as HTTP/1.1-only for a day and retry over HTTP/1.1",
        section: "network",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::Immediate,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "network.autotune.prewarm",
        label: "Pre-warm Connections",
        description: "Open the provider's connection when a session opens, so the first request skips the handshake",
        section: "network",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::Immediate,
        clients: Clients::Both,
    },
];

/// The current value of a network row, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    let net = &config.network;
    match dotted_key {
        "network.dns.mode" => Some(net.dns.mode.as_str().to_string()),
        "network.dns.encrypted_only" => Some(net.dns.encrypted_only.to_string()),
        "network.ip_family" => Some(net.ip_family.as_str().to_string()),
        "network.autotune.http1_fallback" => Some(net.autotune.http1_fallback.to_string()),
        "network.autotune.prewarm" => Some(net.autotune.prewarm.to_string()),
        _ => None,
    }
}

/// Apply `value` when `dotted_key` is a network row; `false` for any other key.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    let net = &mut config.network;
    match (dotted_key, value) {
        ("network.dns.mode", toml::Value::String(s)) => {
            if let Some(mode) = DnsMode::parse(s) {
                net.dns.mode = mode;
            }
        }
        ("network.dns.encrypted_only", toml::Value::Boolean(b)) => net.dns.encrypted_only = *b,
        ("network.ip_family", toml::Value::String(s)) => {
            if let Some(family) = IpFamily::parse(s) {
                net.ip_family = family;
            }
        }
        ("network.autotune.http1_fallback", toml::Value::Boolean(b)) => {
            net.autotune.http1_fallback = *b;
        }
        ("network.autotune.prewarm", toml::Value::Boolean(b)) => net.autotune.prewarm = *b,
        (key, _) => return ENTRIES.iter().any(|e| e.dotted_key == key),
    }
    true
}

#[cfg(test)]
#[path = "registry_network_tests.rs"]
mod registry_network_tests;
