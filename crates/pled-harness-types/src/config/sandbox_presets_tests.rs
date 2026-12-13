use super::*;

#[test]
fn keys_round_trip_and_are_unique() {
    let mut seen = std::collections::BTreeSet::new();
    for preset in SandboxPreset::ALL {
        assert_eq!(SandboxPreset::parse(preset.key()), Some(preset));
        assert!(seen.insert(preset.key()));
        assert!(!preset.label().is_empty() && !preset.description().is_empty());
    }
    assert_eq!(SandboxPreset::parse("cobol"), None);
}

#[test]
fn toolchains_default_on_credentials_off() {
    let presets = SandboxPresets::default();
    for preset in SandboxPreset::ALL {
        assert_eq!(presets.is_enabled(preset), !preset.is_credential());
    }
}

#[test]
fn set_flips_one_preset_and_serde_uses_the_keys() {
    let mut presets = SandboxPresets::default();
    presets.set(SandboxPreset::GithubCli, true);
    presets.set(SandboxPreset::Go, false);
    let enabled: Vec<_> = presets.enabled().map(SandboxPreset::key).collect();
    assert_eq!(enabled, ["rust", "node", "python", "java", "github_cli"]);

    let value = serde_json::to_value(&presets).unwrap();
    let table = value.as_object().unwrap();
    for preset in SandboxPreset::ALL {
        assert!(table.contains_key(preset.key()), "{}", preset.key());
    }
    let partial: SandboxPresets = serde_json::from_str(r#"{"rust":false}"#).unwrap();
    assert!(!partial.rust && partial.node && !partial.npm_auth);
}
