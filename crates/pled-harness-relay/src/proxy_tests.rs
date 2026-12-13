use std::net::IpAddr;

use super::TrustedProxies;

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn header_is_ignored_without_a_trusted_peer() {
    let p = TrustedProxies::parse(&["10.0.0.0/8"]).unwrap();
    assert_eq!(
        p.client_ip(ip("203.0.113.9"), Some("1.2.3.4")),
        ip("203.0.113.9")
    );
    assert_eq!(
        TrustedProxies::none().client_ip(ip("10.0.0.1"), Some("1.2.3.4")),
        ip("10.0.0.1")
    );
}

#[test]
fn trusted_peer_yields_the_rightmost_entry() {
    let p = TrustedProxies::parse(&["10.0.0.0/8", "::1"]).unwrap();
    assert_eq!(
        p.client_ip(ip("10.1.2.3"), Some("9.9.9.9, 1.2.3.4")),
        ip("1.2.3.4")
    );
    assert_eq!(p.client_ip(ip("::1"), Some("1.2.3.4")), ip("1.2.3.4"));
    assert_eq!(p.client_ip(ip("10.1.2.3"), Some("garbage")), ip("10.1.2.3"));
    assert_eq!(p.client_ip(ip("10.1.2.3"), None), ip("10.1.2.3"));
}

#[test]
fn bad_entries_are_rejected() {
    assert!(TrustedProxies::parse(&["nope"]).is_err());
    assert!(TrustedProxies::parse(&["10.0.0.0/33"]).is_err());
}
