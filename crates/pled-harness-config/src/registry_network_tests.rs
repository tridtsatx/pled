use pled_harness_types::{Config, DnsMode, IpFamily};

use super::ENTRIES;
use crate::registry::{
    SettingsTab, apply_to_config, find_entry, placement, read_value, reset_in_config, validate,
};

#[test]
fn every_network_row_is_registered_and_placed_on_the_network_tab() {
    for entry in &ENTRIES {
        assert_eq!(find_entry(entry.dotted_key), Some(entry));
        let group = placement(entry.dotted_key).expect("placed");
        assert_eq!(group.tab, SettingsTab::Network, "{}", entry.dotted_key);
        let cfg = Config::default();
        assert_eq!(
            read_value(&cfg, entry.dotted_key).as_deref(),
            Some(entry.default_value),
            "{} default",
            entry.dotted_key
        );
    }
}

#[test]
fn network_rows_round_trip_through_validate_and_apply() {
    let mut cfg = Config::default();
    for (key, value) in [
        ("network.dns.mode", "custom"),
        ("network.dns.encrypted_only", "false"),
        ("network.ip_family", "v6"),
        ("network.autotune.http1_fallback", "false"),
        ("network.autotune.prewarm", "false"),
    ] {
        let parsed = validate(key, value).unwrap();
        apply_to_config(&mut cfg, key, &parsed);
        assert_eq!(read_value(&cfg, key).as_deref(), Some(value), "{key}");
    }
    assert_eq!(cfg.network.dns.mode, DnsMode::Custom);
    assert_eq!(cfg.network.ip_family, IpFamily::V6);
    assert!(!cfg.network.dns.encrypted_only);

    for entry in &ENTRIES {
        reset_in_config(&mut cfg, entry.dotted_key);
    }
    assert_eq!(cfg.network, pled_harness_types::NetworkConfig::default());
}

#[test]
fn invalid_network_values_are_refused() {
    assert!(validate("network.dns.mode", "dot").is_err());
    assert!(validate("network.ip_family", "ipv4").is_err());
    assert!(validate("network.autotune.prewarm", "yes").is_err());
}
