use super::*;
use crate::registry::{apply_to_config, find_entry, read_value, validate};

#[test]
fn remote_is_off_by_default_and_points_at_the_pled_relay() {
    let config = Config::default();
    assert_eq!(
        read_value(&config, "remote.enabled").as_deref(),
        Some("false")
    );
    assert_eq!(
        read_value(&config, "remote.relay_url").as_deref(),
        Some("wss://rc.pled.sh/v1/relay")
    );
    for entry in ENTRIES {
        assert_eq!(
            read_value(&config, entry.dotted_key).as_deref(),
            Some(entry.default_value),
            "{} default matches the registry row",
            entry.dotted_key
        );
    }
}

#[test]
fn a_relay_url_edit_is_validated_and_applied() {
    let mut config = Config::default();
    let value = validate("remote.relay_url", " wss://relay.example/v1/relay ").unwrap();
    apply_to_config(&mut config, "remote.relay_url", &value);
    assert_eq!(config.remote.relay_url, "wss://relay.example/v1/relay");

    assert!(validate("remote.relay_url", "http://relay.example").is_err());
    assert!(validate("remote.relay_url", "ws://relay.example").is_err());
    assert!(validate("remote.relay_url", "").is_err());

    let value = validate("remote.enabled", "true").unwrap();
    apply_to_config(&mut config, "remote.enabled", &value);
    assert!(config.remote.enabled);
    assert!(find_entry("remote.enabled").is_some());
}
