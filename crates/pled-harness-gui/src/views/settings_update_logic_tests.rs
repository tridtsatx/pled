use pled_harness_types::{UpdatePhase, UpdateStatus};

use super::*;

fn status(latest: Option<&str>, can_auto: bool, phase: UpdatePhase) -> UpdateStatus {
    UpdateStatus {
        current: "1.1.0".into(),
        latest: latest.map(str::to_string),
        variant: "v3".into(),
        source: Default::default(),
        can_auto,
        checked_at: Some(1_000),
        phase,
        ..UpdateStatus::default()
    }
}

#[test]
fn the_chip_names_the_new_version_only_when_there_is_one() {
    let idle = status(Some("1.2.0"), true, UpdatePhase::Idle);
    assert_eq!(chip_label(&idle).as_deref(), Some("Update 1.2.0"));
    assert_eq!(
        chip_label(&status(Some("1.1.0"), true, UpdatePhase::Idle)),
        None
    );
    assert_eq!(chip_label(&status(None, true, UpdatePhase::Idle)), None);
    let done = status(
        Some("1.2.0"),
        true,
        UpdatePhase::Installed {
            version: "1.2.0".into(),
        },
    );
    assert_eq!(chip_label(&done).as_deref(), Some("Restart · 1.2.0"));
}

#[test]
fn update_now_needs_a_newer_release_and_a_replaceable_binary() {
    assert!(can_install(&status(Some("1.2.0"), true, UpdatePhase::Idle)));
    assert!(!can_install(&status(
        Some("1.2.0"),
        false,
        UpdatePhase::Idle
    )));
    assert!(!can_install(&status(
        Some("1.1.0"),
        true,
        UpdatePhase::Idle
    )));
    assert!(!can_install(&status(
        Some("1.2.0"),
        true,
        UpdatePhase::Installing
    )));
    assert!(!can_install(&status(
        Some("1.2.0"),
        true,
        UpdatePhase::Checking
    )));
    let done = UpdatePhase::Installed {
        version: "1.2.0".into(),
    };
    assert!(!can_install(&status(Some("1.2.0"), true, done)));
}

#[test]
fn a_binary_that_cannot_update_itself_points_at_the_installer() {
    assert!(manual_hint(&status(Some("1.2.0"), false, UpdatePhase::Idle)).is_some());
    assert!(manual_hint(&status(Some("1.2.0"), true, UpdatePhase::Idle)).is_none());
    assert!(manual_hint(&status(Some("1.1.0"), false, UpdatePhase::Idle)).is_none());
    let mut dev = status(Some("1.2.0"), false, UpdatePhase::Idle);
    dev.variant = "dev".into();
    assert!(manual_hint(&dev).unwrap().contains("development build"));
    assert_eq!(running_line(&dev), "1.1.0 (development build)");
}

#[test]
fn managed_updates_offer_no_installer_command_even_for_dev_builds() {
    let mut managed = status(Some("1.2.0"), false, UpdatePhase::Idle);
    managed.variant = "dev".into();
    managed.source = UpdateSource::Managed("scoop".into());
    let hint = manual_hint(&managed).unwrap();
    assert!(
        hint.contains("scoop") && !hint.contains("installer"),
        "{hint}"
    );
    assert_eq!(managed.source.command(), None);
    managed.source = UpdateSource::PackageManager;
    assert!(manual_hint(&managed).unwrap().contains("package manager"));
    assert_eq!(managed.source.command(), None);
    managed.source = UpdateSource::PowerShell;
    assert_eq!(
        managed.source.command(),
        Some("irm https://pled.sh/install.ps1 | iex")
    );
}

#[test]
fn lines_describe_the_state() {
    let idle = status(Some("1.2.0"), true, UpdatePhase::Idle);
    assert_eq!(running_line(&idle), "1.1.0 (v3)");
    assert_eq!(latest_line(&idle), "1.2.0 is available");
    assert_eq!(
        latest_line(&status(Some("1.1.0"), true, UpdatePhase::Idle)),
        "1.1.0 (up to date)"
    );
    assert_eq!(
        latest_line(&status(None, true, UpdatePhase::Idle)),
        "No release for this system yet"
    );
    assert_eq!(latest_line(&UpdateStatus::default()), "Not checked yet");
    assert_eq!(checked_line(&idle, 1_000 + 7_200), "Checked 2 h ago");
    assert_eq!(checked_line(&UpdateStatus::default(), 5), "Never checked");
    assert_eq!(phase_line(&idle), None);
    let failed = status(
        None,
        true,
        UpdatePhase::Failed {
            message: "boom".into(),
        },
    );
    assert_eq!(phase_line(&failed).as_deref(), Some("Failed: boom"));
}

#[test]
fn a_check_with_no_release_is_not_reported_as_unchecked() {
    let mut none = status(None, true, UpdatePhase::Idle);
    assert_eq!(latest_line(&none), "No release for this system yet");
    assert_eq!(checked_line(&none, 1_000), "Checked just now");

    none.checked_at = None;
    assert_eq!(latest_line(&none), "Not checked yet");
}

#[test]
fn latest_line_names_a_release_once_there_is_one() {
    let newer = latest_line(&status(Some("1.2.0"), true, UpdatePhase::Idle));
    let same = latest_line(&status(Some("1.1.0"), true, UpdatePhase::Idle));
    assert!(newer.contains("1.2.0") && same.contains("1.1.0"));
    assert_ne!(newer.replace("1.2.0", ""), same.replace("1.1.0", ""));
}
