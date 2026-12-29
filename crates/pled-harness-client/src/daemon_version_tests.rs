use super::*;

#[test]
fn only_a_numerically_older_daemon_is_older() {
    assert!(is_older("1.0.9", "1.1.0"));
    assert!(is_older("0.4.1", "0.5.0"));
    assert!(is_older("1.1", "1.1.0"));
    assert!(is_older("1.1.0-dev", "1.2.0+abc"));
    assert!(!is_older("1.1.0", "1.1.0"));
    assert!(!is_older("1.10.0", "1.9.0"));
    assert!(!is_older("dev", "1.0.0"));
    assert!(!is_older("1.0.0", "t"));
}

#[test]
fn another_build_of_the_same_version_is_replaceable() {
    assert!(is_older("1.1.0+8e7dc6b", "1.1.0+99f6360"));
    assert!(is_older("1.1.0+8e7dc6b", "1.1.0+8e7dc6b.dirty"));
    assert!(
        is_older("1.1.0", "1.1.0+8e7dc6b"),
        "a build without git is another build"
    );
    assert!(is_older("1.1.0+8e7dc6b", "1.1.0"));
    assert!(!is_older("1.1.0+8e7dc6b", "1.1.0+8e7dc6b"));
    assert!(!is_older("1.1.0-dev+abc", "1.1.0-dev+abc"));
}

#[test]
fn a_newer_version_is_never_replaced_whatever_the_build() {
    assert!(!is_older("1.2.0+8e7dc6b", "1.1.0+99f6360"));
    assert!(!is_older("1.2.0", "1.1.0+99f6360"));
    assert!(is_older("1.0.0+99f6360", "1.1.0+8e7dc6b"));
}

#[test]
fn channel_switch_detects_nightly_vs_stable() {
    assert!(is_channel_switch("1.4.0-nightly.20261229+abc", "1.3.1+def"));
    assert!(is_channel_switch("1.3.1+def", "1.3.1-nightly.20261229+abc"));
    assert!(!is_channel_switch("1.3.1+def", "1.4.0+xyz"));
    assert!(!is_channel_switch(
        "1.3.1-nightly.20261228+a",
        "1.3.1-nightly.20261229+b"
    ));
}

#[test]
fn display_names_both_builds_and_the_remedy() {
    let mut change = DaemonVersionChange {
        daemon_version: "0.4.1".into(),
        daemon_protocol: 13,
        client_version: "0.5.0".into(),
        client_protocol: 14,
        outcome: DaemonOutcome::Restarted,
    };
    assert_eq!(change.versions(), "0.4.1 → 0.5.0 · protocol 13 → 14");
    assert_eq!(
        change.to_string(),
        "daemon was running an older build (0.4.1 → 0.5.0 · protocol 13 → 14); restarted it"
    );
    change.outcome = DaemonOutcome::KeptBusy;
    let busy = change.to_string();
    assert!(busy.contains("is busy"), "{busy}");
    assert!(busy.contains("`pled daemon stop`"), "{busy}");
    assert!(!busy.contains('\n'), "one line for stderr and logs: {busy}");
}

#[test]
fn nightly_versions_compare_stamps_and_builds() {
    assert!(is_older(
        "1.3.1-nightly.20261228+a",
        "1.3.1-nightly.20261229+b"
    ));
    assert!(is_older(
        "1.3.1-nightly.20261229.1+a",
        "1.3.1-nightly.20261229.2+a"
    ));
    assert!(is_older(
        "1.3.1-nightly.20261229+a",
        "1.3.1-nightly.20261229+b"
    ));
    assert!(!is_older(
        "1.3.1-nightly.20261229+a",
        "1.3.1-nightly.20261229+a"
    ));
    assert!(!is_older(
        "1.3.1-nightly.20261230+a",
        "1.3.1-nightly.20261229+b"
    ));
}

#[test]
fn pending_update_marker_matches_and_clears() {
    let dir = tempfile::tempdir().expect("dir");
    let opts = ClientOptions::new(
        pled_harness_config::Paths::under(dir.path()),
        "1.3.1+abcdef",
    );
    let marker = opts.paths.state_dir.join("update-pending.json");
    std::fs::create_dir_all(&opts.paths.state_dir).expect("mkdir");
    std::fs::write(&marker, r#"{"target_version":"1.3.1","channel":"stable"}"#).expect("write");

    assert!(pending_update_matches(&opts, "1.3.1+abcdef"));
    assert!(pending_update_matches(&opts, "1.3.1"));
    assert!(!pending_update_matches(&opts, "1.3.2+abcdef"));

    clear_pending_update(&opts);
    assert!(!marker.exists());
}
