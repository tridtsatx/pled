use super::*;

#[test]
fn versions_compare_numerically() {
    assert!(version_newer("1.10.0", "1.9.9"));
    assert!(version_newer("1.1.1", "1.1"));
    assert!(!version_newer("1.1.0", "1.1"));
    assert!(!version_newer("1.1.0", "1.1.0+8e7dc6b"));
    assert!(!version_newer("1.0.9", "1.1.0"));
    assert!(version_newer("2", "1.99.99"));
}

#[test]
fn pre_release_and_build_suffixes_are_ignored() {
    assert_eq!(parse_version("1.2.3-rc1+abc"), Some(vec![1, 2, 3]));
    assert!(!version_newer("1.2.0-rc1", "1.2.0"));
    assert!(version_newer("1.3.0", "1.2.0-rc1"));
}

#[test]
fn garbage_is_never_newer() {
    for bad in ["", "x.y", "1..2", "latest", "1.2.x"] {
        assert!(!version_newer(bad, "0.0.1"), "{bad}");
        assert!(!version_newer("9.9.9", bad), "{bad}");
    }
}

fn status(latest: Option<&str>, can_auto: bool, phase: UpdatePhase) -> UpdateStatus {
    UpdateStatus {
        current: "1.1.0".into(),
        latest: latest.map(str::to_string),
        variant: "v3".into(),
        source: Default::default(),
        can_auto,
        checked_at: None,
        phase,
        ..UpdateStatus::default()
    }
}

#[test]
fn only_installers_have_copyable_commands() {
    assert_eq!(
        UpdateSource::PowerShell.command(),
        Some("irm https://pled.sh/install.ps1 | iex")
    );
    assert_eq!(
        UpdateSource::Shell.command(),
        Some("curl -fsSL https://pled.sh | sh -s -- update")
    );
    assert_eq!(UpdateSource::PackageManager.command(), None);
    assert_eq!(UpdateSource::Managed("winget".into()).command(), None);
    assert_eq!(
        UpdateSource::default() == UpdateSource::PowerShell,
        cfg!(windows)
    );
}

#[test]
fn installed_version_takes_precedence_over_the_listing() {
    let done = status(
        Some("1.3.0"),
        true,
        UpdatePhase::Installed {
            version: "1.2.0".into(),
        },
    );
    assert_eq!(done.notice_version(), Some("1.2.0"));
}

#[test]
fn status_round_trips_through_json() {
    let mut value = status(
        Some("1.2.0"),
        false,
        UpdatePhase::Failed {
            message: "boom".into(),
        },
    );
    value.source = UpdateSource::Managed("winget".into());
    let json = serde_json::to_string(&value).unwrap();
    assert_eq!(serde_json::from_str::<UpdateStatus>(&json).unwrap(), value);
}

#[test]
fn nightly_versions_parse_and_compare_including_respins() {
    assert_eq!(
        parse_nightly_version("1.3.1-nightly.20261229"),
        Some((vec![1, 3, 1], vec![20261229]))
    );
    assert_eq!(
        parse_nightly_version("1.3.1-nightly.20261229.2+abc"),
        Some((vec![1, 3, 1], vec![20261229, 2]))
    );
    assert!(version_newer(
        "1.3.1-nightly.20261230",
        "1.3.1-nightly.20261229"
    ));
    assert!(version_newer(
        "1.3.1-nightly.20261229.2",
        "1.3.1-nightly.20261229.1"
    ));
    assert!(version_newer(
        "1.3.1-nightly.20261229.1",
        "1.3.1-nightly.20261229"
    ));
    assert!(version_newer(
        "1.3.2-nightly.20260101",
        "1.3.1-nightly.20261229"
    ));
    assert!(!version_newer(
        "1.3.1-nightly.20261229",
        "1.3.1-nightly.20261229"
    ));
}

#[test]
fn available_and_can_install_target_guard_target_channel() {
    let mut s = status(Some("1.3.0"), true, UpdatePhase::Idle);
    s.channel = UpdateChannel::Stable;
    s.running_channel = UpdateChannel::Stable;
    s.target_channel = Some(UpdateChannel::Nightly);
    assert!(!s.available());
    assert!(!s.can_install_target());

    s.target_channel = Some(UpdateChannel::Stable);
    assert!(s.available());
    assert!(s.can_install_target());

    // Rollback from nightly -> stable with lower numeric version is allowed only when target_channel matches.
    let mut rb = status(Some("1.3.1"), true, UpdatePhase::Idle);
    rb.current = "1.4.0-nightly.20261229".into();
    rb.running_channel = UpdateChannel::Nightly;
    rb.channel = UpdateChannel::Stable;
    rb.target_channel = Some(UpdateChannel::Nightly);
    assert!(!rb.can_install_target());
    rb.target_channel = Some(UpdateChannel::Stable);
    assert!(rb.can_install_target());
    assert!(!rb.available());
}

#[test]
fn command_for_includes_nightly_flag_and_env() {
    assert_eq!(
        UpdateSource::Shell.command_for(UpdateChannel::Nightly),
        Some("curl -fsSL https://pled.sh | sh -s -- update --channel nightly")
    );
    assert_eq!(
        UpdateSource::PowerShell.command_for(UpdateChannel::Nightly),
        Some("$env:PLED_CHANNEL='nightly'; irm https://pled.sh/install.ps1 | iex")
    );
    assert_eq!(
        UpdateSource::PackageManager.command_for(UpdateChannel::Nightly),
        None
    );
}
