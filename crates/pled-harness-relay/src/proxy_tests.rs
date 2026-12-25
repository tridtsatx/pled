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

#[test]
fn ipv6_rate_limit_key_masks_to_64_and_unwraps_v4_mapped() {
    assert_eq!(
        super::rate_limit_key(ip("2001:db8:1:2::1")),
        super::rate_limit_key(ip("2001:db8:1:2:ffff::9"))
    );
    assert_ne!(
        super::rate_limit_key(ip("2001:db8:1:2::1")),
        super::rate_limit_key(ip("2001:db8:1:3::1"))
    );
    assert_eq!(
        super::rate_limit_key(ip("::ffff:203.0.113.7")),
        ip("203.0.113.7")
    );
}

#[test]
fn forwarded_for_picks_the_last_header_line() {
    let mut headers = axum::http::HeaderMap::new();
    headers.append(
        "x-forwarded-for",
        axum::http::HeaderValue::from_static("198.51.100.1"),
    );
    headers.append(
        "x-forwarded-for",
        axum::http::HeaderValue::from_static("203.0.113.9"),
    );
    assert_eq!(super::forwarded_for(&headers), Some("203.0.113.9"));
}
