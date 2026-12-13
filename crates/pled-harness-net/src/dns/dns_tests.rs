use pled_harness_types::{CustomDnsServer, DnsConfig, DnsMode, DnsProtocol, IpFamily, TRUSTED_DNS};

use super::candidates::{build, fingerprint};
use super::is_local_name;

fn custom(name: &str, url: &str, ips: &[&str]) -> CustomDnsServer {
    CustomDnsServer {
        name: name.to_string(),
        url: url.to_string(),
        ips: ips.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn local_names_stay_on_the_system_resolver() {
    for local in [
        "localhost",
        "LOCALHOST.",
        "printer.local",
        "nas.home.arpa",
        "build.internal",
        "app.localhost",
        "intranet",
    ] {
        assert!(is_local_name(local), "{local}");
    }
    for public in ["api.devin.ai", "openrouter.ai", "local.example.com"] {
        assert!(!is_local_name(public), "{public}");
    }
}

#[test]
fn auto_mode_offers_doh_and_dot_of_every_enabled_trusted_resolver() {
    let mut dns = DnsConfig::default();
    let (all, refused) = build(&dns, IpFamily::Auto);
    assert_eq!(all.len(), TRUSTED_DNS.len() * 2);
    assert!(refused.is_empty());
    let cloudflare: Vec<_> = all
        .iter()
        .filter(|c| c.id.starts_with("cloudflare/"))
        .collect();
    assert_eq!(cloudflare[0].protocol, DnsProtocol::Doh);
    assert_eq!(cloudflare[0].host, "cloudflare-dns.com");
    assert_eq!(cloudflare[0].path, "/dns-query");
    assert_eq!(cloudflare[1].protocol, DnsProtocol::Dot);
    assert_eq!(
        (cloudflare[1].host.as_str(), cloudflare[1].port),
        ("one.one.one.one", 853)
    );

    dns.disabled = vec!["google".to_string(), "quad9".to_string()];
    let (some, _) = build(&dns, IpFamily::Auto);
    assert_eq!(some.len(), (TRUSTED_DNS.len() - 2) * 2);
    assert!(!some.iter().any(|c| c.id.starts_with("google/")));
}

/// Encrypted-only off: every trusted provider's plain resolver (port 53 on the
/// same addresses) joins its DoH/DoT endpoints.
#[test]
fn plain_trusted_resolvers_join_when_encrypted_only_is_off() {
    let dns = DnsConfig {
        encrypted_only: false,
        ..DnsConfig::default()
    };
    let (all, refused) = build(&dns, IpFamily::Auto);
    assert!(refused.is_empty());
    assert_eq!(all.len(), TRUSTED_DNS.len() * 3);
    let plain = all
        .iter()
        .find(|c| c.id == "cloudflare/plain")
        .expect("cloudflare plain");
    assert_eq!(plain.protocol, DnsProtocol::Plain);
    assert_eq!((plain.host.as_str(), plain.port), ("1.1.1.1", 53));

    let (v6, _) = build(&dns, IpFamily::V6);
    let plain6 = v6
        .iter()
        .find(|c| c.id == "cloudflare/plain")
        .expect("v6 plain");
    assert!(plain6.ips.iter().all(std::net::IpAddr::is_ipv6));
}

#[test]
fn custom_mode_uses_only_custom_resolvers_and_system_none() {
    let dns = DnsConfig {
        mode: DnsMode::Custom,
        custom: vec![custom("Home", "tls://dns.home.example", &["192.0.2.53"])],
        ..DnsConfig::default()
    };
    let (list, _) = build(&dns, IpFamily::Auto);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "custom:Home/dot");
    assert_eq!(
        list[0].ips,
        vec!["192.0.2.53".parse::<std::net::IpAddr>().unwrap()]
    );

    let system = DnsConfig {
        mode: DnsMode::System,
        ..dns
    };
    assert!(build(&system, IpFamily::Auto).0.is_empty());
}

#[test]
fn encrypted_only_refuses_plain_resolvers_and_bad_entries_are_reported() {
    let mut dns = DnsConfig {
        mode: DnsMode::Custom,
        custom: vec![
            custom("Router", "udp://192.0.2.1", &[]),
            custom("Broken", "ftp://x", &[]),
            custom("BadIp", "https://dns.example/q", &["not-an-ip"]),
        ],
        ..DnsConfig::default()
    };
    let (list, refused) = build(&dns, IpFamily::Auto);
    assert!(list.is_empty());
    let names: Vec<&str> = refused.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Router", "Broken", "BadIp"]);
    assert_eq!(refused[0].protocol, DnsProtocol::Plain);

    dns.encrypted_only = false;
    let (list, _) = build(&dns, IpFamily::Auto);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].protocol, DnsProtocol::Plain);
    assert_eq!(list[0].ips.len(), 1, "the IP literal is its own address");
}

#[test]
fn ip_family_filters_bootstrap_addresses() {
    let (v6, _) = build(&DnsConfig::default(), IpFamily::V6);
    assert!(
        v6.iter()
            .all(|c| !c.ips.is_empty() && c.ips.iter().all(|ip| ip.is_ipv6()))
    );
    let dns = DnsConfig {
        mode: DnsMode::Custom,
        custom: vec![custom("Only4", "https://dns.example/q", &["192.0.2.1"])],
        ..DnsConfig::default()
    };
    let (list, refused) = build(&dns, IpFamily::V6);
    assert!(list.is_empty());
    assert_eq!(refused[0].reason, "no v6 address");
}

#[test]
fn duplicate_custom_names_stay_distinct_and_fingerprints_track_changes() {
    let dns = DnsConfig {
        mode: DnsMode::Custom,
        custom: vec![
            custom("Home", "https://a.example/q", &["192.0.2.1"]),
            custom("Home", "https://b.example/q", &["192.0.2.2"]),
        ],
        ..DnsConfig::default()
    };
    let (list, _) = build(&dns, IpFamily::Auto);
    assert_eq!(list[0].id, "custom:Home/doh");
    assert_eq!(list[1].id, "custom:Home/doh#2");

    let a = fingerprint(&list, IpFamily::Auto);
    assert_eq!(a, fingerprint(&list, IpFamily::Auto));
    assert_ne!(a, fingerprint(&list, IpFamily::V4));
    assert_ne!(a, fingerprint(&list[..1], IpFamily::Auto));
}

/// Real resolvers over the real network: `cargo test -p pled-harness-net -- --ignored`.
#[tokio::test]
#[ignore = "network"]
async fn trusted_resolvers_answer_over_the_network() {
    let resolver = super::DnsResolver::new(None, Box::new(|| {}));
    resolver.configure(&pled_harness_types::NetworkConfig::default());
    let ips = resolver.resolve_host("example.com").await.unwrap();
    assert!(!ips.is_empty());
    let status = resolver.status();
    assert!(status.active.is_some(), "{status:?}");
}
