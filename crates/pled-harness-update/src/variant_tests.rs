use super::variant::{variant_for, windows_variant_for};

#[test]
fn other_platforms_keep_the_builds_variant() {
    assert_eq!(variant_for("v3", false, true), "v3");
    assert_eq!(variant_for("musl", false, false), "musl");
    assert_eq!(variant_for("macos", false, true), "macos");
    assert_eq!(variant_for("dev", false, true), "dev");
}

#[test]
fn a_windows_build_follows_the_cpu() {
    assert_eq!(variant_for("windows-v2", true, true), "windows-v3");
    assert_eq!(variant_for("windows-v3", true, false), "windows-v2");
    assert_eq!(variant_for("dev-ish", true, false), "windows-v2");
}

#[test]
fn a_windows_source_build_never_updates_itself() {
    assert_eq!(variant_for("dev", true, true), "dev");
}

#[test]
fn the_installer_picks_the_windows_build_by_cpu() {
    assert_eq!(windows_variant_for(true), "windows-v3");
    assert_eq!(windows_variant_for(false), "windows-v2");
}
