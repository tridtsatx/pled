use pled_harness_types::config::sandbox_config::validate_domain;

use super::Allowlist;

fn list(hosts: &[&str]) -> Allowlist {
    let hosts: Vec<String> = hosts.iter().map(|h| (*h).to_owned()).collect();
    Allowlist::new(&hosts, &[80, 443]).unwrap()
}

#[test]
fn exact_host_only() {
    let a = list(&["example.com"]);
    assert!(a.allows("example.com", 443));
    assert!(a.allows("EXAMPLE.com.", 80));
    assert!(!a.allows("www.example.com", 443));
    assert!(!a.allows("evilexample.com", 443));
    assert!(!a.allows("example.com.evil.net", 443));
}

#[test]
fn wildcard_matches_subdomains_not_the_apex() {
    let a = list(&["*.example.com"]);
    assert!(a.allows("api.example.com", 443));
    assert!(a.allows("a.b.example.com", 443));
    assert!(!a.allows("example.com", 443));
    assert!(!a.allows("badexample.com", 443));
    assert!(!a.allows("api.example.com.evil.net", 443));
    assert!(!a.allows(".example.com", 443), "empty label");
    for host in [
        "a..example.com",
        "*.example.com",
        "a.example.com..",
        "a:1.example.com",
    ] {
        assert!(!a.allows(host, 443), "{host}");
    }
}

#[test]
fn ports_are_restricted() {
    let a = list(&["example.com"]);
    assert!(!a.allows("example.com", 22));
    assert!(!a.allows("example.com", 8080));
    let custom = Allowlist::new(&["example.com".to_owned()], &[8443]).unwrap();
    assert!(custom.allows("example.com", 8443));
    assert!(!custom.allows("example.com", 443));
}

#[test]
fn invalid_patterns_are_rejected_with_the_config_error() {
    for raw in [
        "*",
        "*.com",
        "*.co.uk",
        "a*.example.com",
        "*.*.example.com",
        "",
        "  ",
        "*.a..b.com",
        "a:80",
        "https://a.com",
    ] {
        let reason = validate_domain(raw).unwrap_err();
        let err = Allowlist::new(&[raw.to_owned()], &[443]).unwrap_err();
        assert_eq!(err.to_string(), format!("{raw:?}: {reason}"));
    }
}

#[test]
fn ip_literal_needs_an_exact_entry() {
    let a = list(&["*.example.com", "*.216.35", "93.184.216.34"]);
    assert!(a.allows("93.184.216.34", 80));
    assert!(!a.allows("93.184.216.35", 80));
    assert!(!a.allows("[::1]", 80));
}
