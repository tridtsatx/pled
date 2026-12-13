use super::*;

#[test]
fn parses_every_resolver_url_form() {
    let doh = parse_dns_url("https://dns.example/dns-query").unwrap();
    assert_eq!(doh.protocol, DnsProtocol::Doh);
    assert_eq!((doh.host.as_str(), doh.port), ("dns.example", 443));
    assert_eq!(doh.path, "/dns-query");

    let bare_doh = parse_dns_url("https://dns.nextdns.io").unwrap();
    assert_eq!(bare_doh.path, "/dns-query");

    let dot = parse_dns_url("tls://Dns.Example:8853").unwrap();
    assert_eq!(dot.protocol, DnsProtocol::Dot);
    assert_eq!((dot.host.as_str(), dot.port), ("dns.example", 8853));
    assert!(dot.path.is_empty());

    let plain = parse_dns_url("udp://[2001:db8::53]:5353").unwrap();
    assert_eq!(plain.protocol, DnsProtocol::Plain);
    assert_eq!((plain.host.as_str(), plain.port), ("2001:db8::53", 5353));
    assert!(plain.host_is_ip());

    let bare_v6 = parse_dns_url("udp://2001:db8::53").unwrap();
    assert_eq!(bare_v6.port, 53);
}

#[test]
fn rejects_malformed_resolver_urls() {
    for bad in [
        "dns.example",
        "ftp://dns.example",
        "udp://dns.example",
        "tls://dns.example/path",
        "https://user:pw@dns.example/q",
        "tls://dns.example:99999",
        "https:///dns-query",
    ] {
        assert!(parse_dns_url(bad).is_err(), "{bad} should be refused");
    }
}

#[test]
fn trusted_list_is_well_formed() {
    for t in TRUSTED_DNS {
        let doh = parse_dns_url(t.doh).unwrap();
        assert_eq!(doh.protocol, DnsProtocol::Doh, "{}", t.id);
        assert!(!t.dot.is_empty());
        assert!(!t.ips.is_empty() && t.ips.len() <= MAX_DNS_IPS);
        for ip in t.ips {
            assert!(ip.parse::<std::net::IpAddr>().is_ok(), "{ip}");
        }
    }
    assert!(find_trusted_dns("quad9").is_some());
}

#[test]
fn network_section_defaults_and_round_trip() {
    let cfg = NetworkConfig::default();
    assert_eq!(cfg.dns.mode, DnsMode::Auto);
    assert!(cfg.dns.encrypted_only);
    assert!(cfg.autotune.http1_fallback && cfg.autotune.prewarm);
    assert_eq!(cfg.ip_family, IpFamily::Auto);

    let json = serde_json::json!({
        "ip_family": "v4",
        "dns": {
            "mode": "custom",
            "disabled": ["google"],
            "custom": [{ "name": "Home", "url": "tls://dns.home", "ips": ["192.0.2.1"] }]
        },
        "autotune": { "prewarm": false }
    });
    let parsed: NetworkConfig = serde_json::from_value(json).unwrap();
    assert_eq!(parsed.ip_family, IpFamily::V4);
    assert_eq!(parsed.dns.mode, DnsMode::Custom);
    assert!(parsed.dns.encrypted_only, "absent keys keep their default");
    assert!(!parsed.dns.trusted_enabled("google"));
    assert!(parsed.dns.trusted_enabled("cloudflare"));
    assert!(!parsed.autotune.prewarm && parsed.autotune.http1_fallback);
    let back: NetworkConfig =
        serde_json::from_value(serde_json::to_value(&parsed).unwrap()).unwrap();
    assert_eq!(back, parsed);
}
