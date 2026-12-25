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
        Some("wss://pled.sh/v1/relay")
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

#[test]
fn local_listen_is_validated_applied_and_repaired_on_load() {
    let mut config = Config::default();
    assert_eq!(
        read_value(&config, "remote.local_listen").as_deref(),
        Some("")
    );

    let value = validate("remote.local_listen", "127.0.0.1:0").unwrap();
    apply_to_config(&mut config, "remote.local_listen", &value);
    assert_eq!(config.remote.local_listen.as_deref(), Some("127.0.0.1:0"));

    let value = validate("remote.local_listen", "[::1]:47321").unwrap();
    apply_to_config(&mut config, "remote.local_listen", &value);
    assert_eq!(config.remote.local_listen.as_deref(), Some("[::1]:47321"));

    let empty = validate("remote.local_listen", "").unwrap();
    apply_to_config(&mut config, "remote.local_listen", &empty);
    assert_eq!(config.remote.local_listen, None);

    for bad in [
        "0.0.0.0:47321",
        "192.168.1.2:47321",
        "localhost:47321",
        "127.0.0.1",
    ] {
        assert!(
            matches!(
                validate("remote.local_listen", bad),
                Err(ValidationError::InvalidLocalListen { .. })
            ),
            "{bad}"
        );
    }

    let (parsed, report) =
        crate::parse_with_report("[remote]\nlocal_listen = \"0.0.0.0:47321\"\n").unwrap();
    assert_eq!(parsed.remote.local_listen, None);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.key == "remote.local_listen"),
        "{report:?}"
    );
}
