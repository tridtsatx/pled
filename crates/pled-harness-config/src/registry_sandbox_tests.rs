use pled_harness_types::{Config, SandboxConfig, SandboxMode, SandboxNetwork, SandboxPreset};

use super::ENTRIES;
use crate::registry::{
    SettingsTab, ValidationError, apply_to_config, find_entry, placement, read_value,
    reset_in_config, validate, validate_config,
};

#[test]
fn every_sandbox_row_is_registered_described_and_placed_on_the_sandbox_tab() {
    for entry in &ENTRIES {
        assert_eq!(find_entry(entry.dotted_key), Some(entry));
        assert!(entry.dotted_key.starts_with("sandbox."));
        assert!(!entry.summary().is_empty(), "{}", entry.dotted_key);
        assert!(entry.is_for_gui() && entry.is_for_tui());
        let group = placement(entry.dotted_key).expect("placed");
        assert_eq!(group.tab, SettingsTab::Sandbox, "{}", entry.dotted_key);
        assert_eq!(
            read_value(&Config::default(), entry.dotted_key).as_deref(),
            Some(entry.default_value),
            "{} default",
            entry.dotted_key
        );
    }
    // Every `[sandbox]` field has a row.
    let value = toml::Value::try_from(SandboxConfig::default()).unwrap();
    for (key, field) in value.as_table().unwrap() {
        if let Some(presets) = field.as_table().filter(|_| key == "presets") {
            for preset in presets.keys() {
                assert!(
                    find_entry(&format!("sandbox.presets.{preset}")).is_some(),
                    "{preset}"
                );
            }
        } else {
            assert!(find_entry(&format!("sandbox.{key}")).is_some(), "{key}");
        }
    }
}

#[test]
fn the_default_mode_is_default_and_every_preset_has_a_row_with_its_default() {
    let cfg = Config::default();
    assert_eq!(read_value(&cfg, "sandbox.mode").as_deref(), Some("default"));
    assert_eq!(read_value(&cfg, "sandbox.network").as_deref(), Some("off"));
    for preset in SandboxPreset::ALL {
        let key = format!("sandbox.presets.{}", preset.key());
        let entry = find_entry(&key).expect("registered");
        assert_eq!(
            entry.default_value,
            cfg.sandbox.presets.is_enabled(preset).to_string(),
            "{key}"
        );
    }
}

#[test]
fn rows_round_trip_through_validate_and_apply() {
    let mut cfg = Config::default();
    for (key, value) in [
        ("sandbox.mode", "strict"),
        ("sandbox.network", "allowlist"),
        ("sandbox.allow_read", "/opt/sdk, ~/data"),
        ("sandbox.allow_write", "~/scratch, $HOME/out"),
        ("sandbox.deny_read", "~/.config/rclone"),
        ("sandbox.network_allow", "crates.io, *.github.com"),
        ("sandbox.presets.rust", "false"),
        ("sandbox.presets.github_cli", "true"),
    ] {
        let parsed = validate(key, value).unwrap();
        apply_to_config(&mut cfg, key, &parsed);
        assert_eq!(read_value(&cfg, key).as_deref(), Some(value), "{key}");
    }
    assert_eq!(cfg.sandbox.mode, SandboxMode::Strict);
    assert_eq!(cfg.sandbox.network, SandboxNetwork::Allowlist);
    assert_eq!(cfg.sandbox.allow_write, ["~/scratch", "$HOME/out"]);
    assert_eq!(cfg.sandbox.network_allow, ["crates.io", "*.github.com"]);
    assert!(validate_config(&cfg).is_ok());

    for entry in &ENTRIES {
        reset_in_config(&mut cfg, entry.dotted_key);
    }
    assert_eq!(cfg.sandbox, SandboxConfig::default());
}

#[test]
fn a_preset_row_flips_one_switch_and_leaves_the_rest() {
    let mut cfg = Config::default();
    let parsed = validate("sandbox.presets.go", "false").unwrap();
    apply_to_config(&mut cfg, "sandbox.presets.go", &parsed);
    assert!(!cfg.sandbox.presets.go && cfg.sandbox.presets.rust);
    assert_eq!(
        read_value(&cfg, "sandbox.presets.go").as_deref(),
        Some("false")
    );
    assert!(validate("sandbox.presets.go", "maybe").is_err());
}

#[test]
fn values_are_normalized_on_the_way_in() {
    let parsed = validate("sandbox.network_allow", " Crates.IO ,*.GitHub.com.,, ").unwrap();
    let items: Vec<_> = parsed
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(items, ["crates.io", "*.github.com"]);
}

#[test]
fn invalid_values_are_refused() {
    assert!(validate("sandbox.mode", "paranoid").is_err());
    assert!(validate("sandbox.network", "on").is_err());
    for key in [
        "sandbox.allow_read",
        "sandbox.allow_write",
        "sandbox.deny_read",
    ] {
        for bad in ["relative/dir", "~bob/x", "/ok, nope"] {
            let err = validate(key, bad).unwrap_err();
            assert!(
                matches!(err, ValidationError::InvalidSandboxPath { .. }),
                "{key} {bad}"
            );
        }
    }
    for bad in [
        "*",
        "*.com",
        "*.co.uk",
        "a..b",
        "exa mple.com",
        "https://x.org",
        "a.com:443",
    ] {
        assert!(validate("sandbox.network_allow", bad).is_err(), "{bad}");
    }
    let many = (0..300)
        .map(|n| format!("/d{n}"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(validate("sandbox.allow_write", &many).is_err());
}

#[test]
fn config_load_reports_the_first_invalid_network_pattern() {
    for bad in [
        "*.com",
        "*.co.uk",
        "a..b",
        "host:80",
        "https://host",
        "",
        "a.com,b.com",
    ] {
        let text =
            format!("[sandbox]\nmode = 'strict'\nnetwork_allow = ['localhost', '{bad}', '*']");
        let (config, report) = crate::parse_with_report(&text).unwrap();
        assert_eq!(config.sandbox.mode, SandboxMode::Strict);
        assert!(config.sandbox.network_allow.is_empty());
        assert_eq!(report.len(), 1, "{report:?}");
        let issue = &report.issues[0];
        assert_eq!(issue.key, "sandbox.network_allow");
        let rendered = issue.to_string();
        assert!(rendered.contains(&format!("{bad:?}")), "{issue}");
        assert!(rendered.contains("*.example.com"), "{issue}");
        assert!(matches!(
            &issue.kind,
            crate::ConfigIssueKind::Repaired {
                chosen: toml::Value::Array(items),
                ..
            } if items.is_empty()
        ));
    }
    let (config, report) =
        crate::parse_with_report("[sandbox]\nnetwork_allow = [' Crates.IO. ', '*.EXAMPLE.co.uk']")
            .unwrap();
    assert!(report.is_empty(), "{report:?}");
    assert_eq!(
        config.sandbox.network_allow,
        ["crates.io", "*.example.co.uk"]
    );
}

#[test]
fn a_mixed_network_allowlist_is_cleared_in_full_with_the_replacement_reported() {
    let mut config = Config::default();
    config.sandbox.network_allow = vec!["good.test".into(), "*.co.uk".into(), "other.test".into()];
    let repairs = crate::registry::repair_config(&mut config);
    assert!(config.sandbox.network_allow.is_empty());
    assert_eq!(repairs.len(), 1);
    assert_eq!(repairs[0].key, "sandbox.network_allow");
    assert_eq!(repairs[0].chosen, toml::Value::Array(Vec::new()));
    assert!(matches!(
        &repairs[0].reason,
        ValidationError::InvalidSandboxWildcard { pattern } if pattern == "*.co.uk"
    ));
    assert!(validate_config(&config).is_ok());
}

#[test]
fn stored_hosts_are_not_reparsed_as_csv() {
    for raw in ["", "one.test,two.test"] {
        let mut config = Config::default();
        config.sandbox.network_allow = vec![raw.to_owned()];
        assert_eq!(
            validate_config(&config).unwrap_err().key,
            "sandbox.network_allow"
        );
    }
}

#[test]
fn a_hand_edited_bad_entry_is_repaired_to_the_default_not_kept() {
    let mut cfg = Config::default();
    cfg.sandbox.allow_write = vec!["relative/dir".to_owned(), "/ok".to_owned()];
    assert!(validate_config(&cfg).is_err());
    let repairs = crate::registry::repair_config(&mut cfg);
    assert!(repairs.iter().any(|r| r.key == "sandbox.allow_write"));
    assert!(
        cfg.sandbox.allow_write.is_empty(),
        "a widening list fails closed"
    );
}

#[test]
fn a_config_file_without_the_section_loads_as_default_mode() {
    let cfg: Config = toml::from_str("[ui]\nmouse = true\n").unwrap();
    assert_eq!(cfg.sandbox.mode, SandboxMode::Default);
    let partial: Config = toml::from_str("[sandbox]\nmode = \"off\"\n").unwrap();
    assert_eq!(partial.sandbox.mode, SandboxMode::Off);
    assert_eq!(
        partial.sandbox.presets,
        pled_harness_types::SandboxPresets::default()
    );
}
