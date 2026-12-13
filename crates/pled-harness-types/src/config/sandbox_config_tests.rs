use super::*;
use crate::Config;

#[test]
fn defaults_are_default_mode_with_the_toolchain_presets() {
    let cfg = SandboxConfig::default();
    assert_eq!(cfg.mode, SandboxMode::Default);
    assert_eq!(cfg.network, SandboxNetwork::Off);
    assert!(cfg.allow_read.is_empty() && cfg.allow_write.is_empty());
    assert!(cfg.deny_read.is_empty() && cfg.network_allow.is_empty());
    assert_eq!(cfg.presets, SandboxPresets::default());
    assert!(cfg.presets.rust && !cfg.presets.github_cli);
}

#[test]
fn a_config_without_the_section_gets_default_mode() {
    let cfg: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.sandbox.mode, SandboxMode::Default);
    assert_eq!(cfg.sandbox.presets, SandboxPresets::default());

    let partial: Config = serde_json::from_str(r#"{"sandbox":{"mode":"strict"}}"#).unwrap();
    assert_eq!(partial.sandbox.mode, SandboxMode::Strict);
    assert_eq!(partial.sandbox.presets, SandboxPresets::default());
}

#[test]
fn a_partial_presets_table_keeps_the_other_defaults() {
    let cfg: Config =
        serde_json::from_str(r#"{"sandbox":{"presets":{"rust":false,"npm_auth":true}}}"#).unwrap();
    assert!(!cfg.sandbox.presets.rust && cfg.sandbox.presets.node);
    assert!(cfg.sandbox.presets.npm_auth);
}

#[test]
fn modes_round_trip_through_their_names() {
    for name in SandboxMode::OPTIONS {
        assert_eq!(SandboxMode::parse(name).unwrap().as_str(), *name);
    }
    for name in SandboxNetwork::OPTIONS {
        assert_eq!(SandboxNetwork::parse(name).unwrap().as_str(), *name);
    }
    assert_eq!(SandboxMode::parse("on"), None);
    assert_eq!(SandboxNetwork::parse("on"), None);
    assert_eq!(
        serde_json::to_string(&SandboxMode::Strict).unwrap(),
        "\"strict\""
    );
}

#[test]
fn path_entries_must_be_anchored_unless_relative_is_allowed() {
    for ok in [
        "/srv/data",
        "~",
        "~/work",
        "$HOME/work",
        "${XDG_CACHE_HOME}/x",
    ] {
        assert!(validate_path_entry(ok, false).is_ok(), "{ok}");
    }
    for bad in ["", "   ", "work/x", "./x", "../x", "~root/x", "/a\u{7}b"] {
        assert!(validate_path_entry(bad, false).is_err(), "{bad:?}");
    }
    assert!(validate_path_entry("work/x", true).is_ok());
    assert!(validate_path_entry("../sibling", true).is_ok());
    assert!(validate_path_entry("~root/x", true).is_err());
    let long = format!("/{}", "a".repeat(MAX_ENTRY_CHARS));
    assert!(validate_path_entry(&long, false).is_err());
}

#[cfg(windows)]
#[test]
fn absolute_windows_paths_are_valid_but_drive_relative_paths_are_not() {
    for path in [r"C:\work", "d:/data", r"\\server\share\dir", r"\\?\C:\work"] {
        assert_eq!(validate_path_entry(path, false).as_deref(), Ok(path));
    }
    assert!(validate_path_entry("C:relative", false).is_err());
}

#[test]
fn domains_are_normalized_and_wildcards_limited_to_a_subdomain_prefix() {
    assert_eq!(
        validate_domain("*.Example.CO.UK.").as_deref(),
        Ok("*.example.co.uk")
    );
    assert_eq!(validate_domain(" Crates.IO. ").as_deref(), Ok("crates.io"));
    assert_eq!(
        validate_domain("*.GitHub.com").as_deref(),
        Ok("*.github.com")
    );
    assert_eq!(validate_domain("localhost").as_deref(), Ok("localhost"));
    for bad in [
        "*.com",
        "*.CO.UK.",
        "*.github.io",
        "*.localhost",
        "*.127.0.0.1",
    ] {
        assert_eq!(
            validate_domain(bad),
            Err(DomainError::InvalidWildcardBase),
            "{bad:?}"
        );
    }
    for bad in [
        "",
        "*",
        "*.",
        "a..b",
        "example.com..",
        "*.a..b.com",
        "-a.com",
        "a-.com",
        "a.*.com",
        "exa mple.com",
        "https://example.com",
        "example.com:443",
        "example.com/x",
        "[::1]",
    ] {
        assert_eq!(
            validate_domain(bad),
            Err(DomainError::InvalidHost),
            "{bad:?}"
        );
    }
}
