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
