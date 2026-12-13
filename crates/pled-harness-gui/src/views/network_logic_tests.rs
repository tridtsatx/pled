use pled_harness_config::toml;
use pled_harness_types::{
    CustomDnsServer, DnsCandidateStatus, DnsProtocol, MAX_CUSTOM_DNS, MAX_DNS_IPS, NetworkStatus,
};

use super::network_logic::*;

fn server(name: &str) -> CustomDnsServer {
    CustomDnsServer {
        name: name.to_owned(),
        url: "https://dns.example/dns-query".to_owned(),
        ips: Vec::new(),
    }
}

fn candidate(name: &str, latency_ms: Option<u32>, error: Option<&str>) -> DnsCandidateStatus {
    DnsCandidateStatus {
        id: format!("{name}/doh"),
        name: name.to_owned(),
        protocol: DnsProtocol::Doh,
        latency_ms,
        error: error.map(str::to_owned),
        intercepted: None,
    }
}

#[test]
fn toggle_trusted_adds_and_removes_without_duplicates() {
    let off = toggle_trusted(&[], "google", false);
    assert_eq!(off, vec!["google".to_owned()]);
    assert_eq!(toggle_trusted(&off, "google", false), off);
    assert!(toggle_trusted(&off, "google", true).is_empty());
}

#[test]
fn disabled_value_is_string_array_or_removal() {
    assert_eq!(disabled_value(&[]), None);
    let value = disabled_value(&["adguard".to_owned()]);
    assert_eq!(
        value,
        Some(toml::Value::Array(vec![toml::Value::String(
            "adguard".to_owned()
        )]))
    );
}

#[test]
fn custom_value_writes_tables_and_omits_empty_ips() {
    assert_eq!(custom_value(&[]), None);
    let mut with_ips = server("Home");
    with_ips.ips = vec!["192.0.2.53".to_owned()];
    let Some(toml::Value::Array(items)) = custom_value(&[with_ips, server("Work")]) else {
        panic!("expected an array");
    };
    let first = items[0].as_table().expect("table");
    assert_eq!(first["name"].as_str(), Some("Home"));
    assert_eq!(first["url"].as_str(), Some("https://dns.example/dns-query"));
    assert_eq!(first["ips"].as_array().map(Vec::len), Some(1));
    assert!(!items[1].as_table().expect("table").contains_key("ips"));
    // The written value must round-trip into the config type.
    let parsed: Vec<CustomDnsServer> = items
        .into_iter()
        .map(|v| v.try_into().expect("deserializes"))
        .collect();
    assert_eq!(parsed[1], server("Work"));
}

#[test]
fn validate_accepts_and_normalizes() {
    let entry = validate_custom_entry(
        " Home ",
        " tls://dns.home.example ",
        "192.0.2.53, 2001:db8::1 ,",
        &[],
        true,
    )
    .expect("valid");
    assert_eq!(entry.name, "Home");
    assert_eq!(entry.url, "tls://dns.home.example");
    assert_eq!(entry.ips, vec!["192.0.2.53", "2001:db8::1"]);
}

#[test]
fn validate_refuses_plain_only_when_encrypted_only() {
    assert!(validate_custom_entry("Lan", "udp://192.0.2.1", "", &[], true).is_err());
    assert!(validate_custom_entry("Lan", "udp://192.0.2.1", "", &[], false).is_ok());
}

#[test]
fn validate_rejects_bad_input() {
    assert!(validate_custom_entry("", "https://d.example", "", &[], true).is_err());
    assert!(validate_custom_entry("X", "dns.example", "", &[], true).is_err());
    assert!(validate_custom_entry("X", "ftp://dns.example", "", &[], true).is_err());
    let bad_ip = validate_custom_entry("X", "https://d.example", "1.2.3.400", &[], true);
    assert!(bad_ip.is_err_and(|e| e.contains("1.2.3.400")));
    let dup = validate_custom_entry("home", "https://d.example", "", &[server("Home")], true);
    assert!(dup.is_err());
}

#[test]
fn validate_enforces_caps() {
    let full: Vec<CustomDnsServer> = (0..MAX_CUSTOM_DNS)
        .map(|i| server(&format!("s{i}")))
        .collect();
    assert!(validate_custom_entry("new", "https://d.example", "", &full, true).is_err());
    let ips = (0..=MAX_DNS_IPS)
        .map(|i| format!("192.0.2.{i}"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(validate_custom_entry("new", "https://d.example", &ips, &[], true).is_err());
}

#[test]
fn status_lines() {
    let en = pled_harness_i18n::Localizer::builtin();
    let msg = |key: &str, args: &[(&str, pled_harness_i18n::Arg)]| en.get(key, args).expect(key);
    let mut status = NetworkStatus::default();
    assert_eq!(
        pick_line(&status),
        msg("settings-network-system-resolver", &[])
    );
    assert_eq!(
        measured_line(&status, 1_000),
        msg("settings-network-not-measured", &[])
    );

    status.active = Some(candidate("Cloudflare", Some(12), None));
    status.measured_at = Some(1_000);
    assert_eq!(pick_line(&status), "Cloudflare · DoH · 12 ms");
    let measured = |ago: &str| msg("settings-network-measured", &[("ago", ago.into())]);
    assert_eq!(
        measured_line(&status, 1_030),
        measured(&msg("common-ago-now", &[]))
    );
    assert_eq!(
        measured_line(&status, 1_000 + 180),
        measured(&msg("common-ago-minutes", &[("count", 3.into())]))
    );
    assert_eq!(
        measured_line(&status, 1_000 + 7_200),
        measured(&msg("common-ago-hours", &[("count", 2.into())]))
    );

    status.measuring = true;
    assert_eq!(
        measured_line(&status, 1_030),
        msg("settings-network-measuring", &[])
    );
}

#[test]
fn candidate_detail_shows_latency_error_or_interception() {
    assert_eq!(latency_label(None), "—");
    let ok = candidate("A", Some(7), None);
    assert_eq!(candidate_detail(&ok), "7 ms");
    assert!(!candidate_dimmed(&ok));

    let failed = candidate("B", None, Some("timed out"));
    assert_eq!(
        candidate_detail(&failed),
        pled_harness_i18n::Localizer::builtin()
            .get(
                "settings-network-detail-failed",
                &[("error", "timed out".into())]
            )
            .expect("detail-failed")
    );
    assert!(candidate_dimmed(&failed));

    let mut intercepted = candidate("Cloudflare", Some(1), None);
    intercepted.protocol = DnsProtocol::Plain;
    intercepted.intercepted = Some("port 53 is intercepted".to_owned());
    assert_eq!(
        candidate_detail(&intercepted),
        pled_harness_i18n::Localizer::builtin()
            .get(
                "settings-network-detail-intercepted",
                &[("reason", "port 53 is intercepted".into())]
            )
            .expect("detail-intercepted")
    );
    assert!(candidate_dimmed(&intercepted));

    // "Resolver in use" never names an intercepted candidate as Cloudflare.
    let status = NetworkStatus {
        active: Some(intercepted),
        ..NetworkStatus::default()
    };
    assert_eq!(
        pick_line(&status),
        pled_harness_i18n::Localizer::builtin()
            .get("settings-network-system-resolver", &[])
            .expect("system-resolver")
    );
}
