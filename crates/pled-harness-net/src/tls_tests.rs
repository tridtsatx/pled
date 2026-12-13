use super::*;
use crate::{ProxySetting, client_builder};

#[test]
fn every_client_and_the_dns_backend_share_one_root_load() {
    for _ in 0..4 {
        let client = client_builder(&ProxySetting::Disabled)
            .expect("builder")
            .build();
        // A config of the wrong type would make reqwest report "unknown TLS backend".
        assert!(client.is_ok(), "{client:?}");
    }
    let twin = crate::client_builder_http1(&ProxySetting::Disabled)
        .expect("builder")
        .http1_only()
        .build();
    assert!(twin.is_ok(), "{twin:?}");
    for _ in 0..3 {
        let _ = client_config(Alpn::Unset);
    }
    assert_eq!(root_loads(), 1, "the trust store is read once per process");
}

#[test]
fn alpn_follows_the_protocol_the_client_will_speak() {
    let Ok(h2) = client_config(Alpn::H2AndHttp1) else {
        return; // no system roots in this environment
    };
    assert_eq!(h2.alpn_protocols, [b"h2".to_vec(), b"http/1.1".to_vec()]);
    let one = client_config(Alpn::Http1).expect("same roots");
    assert_eq!(one.alpn_protocols, [b"http/1.1".to_vec()]);
    assert!(
        client_config(Alpn::Unset)
            .expect("same roots")
            .alpn_protocols
            .is_empty()
    );
}
