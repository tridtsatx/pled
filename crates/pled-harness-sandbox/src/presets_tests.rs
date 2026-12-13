use pled_harness_types::config::sandbox_config::validate_path_entry;

use super::*;
use crate::defaults::builtin_deny_read;

#[test]
fn every_entry_is_a_valid_home_relative_path_on_both_platforms() {
    for os in [HostOs::Linux, HostOs::Macos] {
        for preset in SandboxPreset::ALL {
            let paths = preset_paths(preset, os);
            for entry in paths.read.iter().chain(paths.write).chain(paths.unprotect) {
                assert!(entry.starts_with("~/"), "{preset:?}: {entry}");
                assert!(validate_path_entry(entry, false).is_ok(), "{entry}");
            }
        }
    }
}

#[test]
fn a_credential_preset_lifts_only_entries_of_the_built_in_secret_list() {
    for os in [HostOs::Linux, HostOs::Macos] {
        let denied: Vec<&str> = builtin_deny_read(os).collect();
        for preset in SandboxPreset::ALL {
            let paths = preset_paths(preset, os);
            if !paths.unprotect.is_empty() {
                assert!(preset.is_credential());
            }
            for entry in paths.unprotect {
                assert!(denied.contains(entry), "{preset:?}: {entry} is not denied");
            }
        }
    }
}

#[test]
fn toolchain_presets_never_open_a_built_in_secret() {
    let denied: Vec<&str> = builtin_deny_read(HostOs::Macos).collect();
    for preset in SandboxPreset::ALL
        .into_iter()
        .filter(|p| !p.is_credential())
    {
        let paths = preset_paths(preset, HostOs::Macos);
        for entry in paths.read.iter().chain(paths.write) {
            assert!(
                !denied
                    .iter()
                    .any(|rule| entry == rule || entry.starts_with(&format!("{rule}/"))),
                "{preset:?}: {entry}"
            );
        }
    }
}
