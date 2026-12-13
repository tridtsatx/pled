use pled_harness_types::{NetworkPolicy, SandboxConfig};

use super::*;

fn ctl(tmp: &tempfile::TempDir, config: &SandboxConfig) -> Arc<SandboxCtl> {
    SandboxCtl::new(&Paths::under(tmp.path()), config)
}

fn mode(mode: SandboxMode) -> SandboxConfig {
    SandboxConfig {
        mode,
        ..SandboxConfig::default()
    }
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap()
}

#[test]
fn a_good_resolution_is_enforced_and_creates_the_private_tmp() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    std::fs::create_dir(&project).unwrap();
    let ctl = ctl(&tmp, &mode(SandboxMode::Default));
    let private = tmp.path().join("private");
    let out = compute(&ctl, &project, &private, None, None);
    assert!(out.resolved && out.policy.is_enforced());
    assert_eq!(out.policy.project_root, canonical(&project));
    assert!(private.is_dir());
    assert!(out.status.warnings.is_empty(), "{:?}", out.status.warnings);
}

#[test]
fn a_bad_project_root_fails_closed_in_an_enforced_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("gone");
    for sandbox_mode in [SandboxMode::Default, SandboxMode::Strict] {
        let ctl = ctl(&tmp, &mode(sandbox_mode));
        let out = compute(&ctl, &missing, &tmp.path().join("t"), None, None);
        assert!(!out.resolved);
        let policy = &out.policy;
        assert_eq!(policy.mode, sandbox_mode);
        assert!(policy.writable_roots.is_empty(), "no write anywhere");
        assert_eq!(policy.read_scope, ReadScope::Listed);
        assert!(policy.read_only_roots.is_empty(), "no read anywhere");
        assert_eq!(policy.network, NetworkPolicy::Blocked);
        assert!(
            out.status.warnings.iter().any(|w| w.contains("refused")),
            "{:?}",
            out.status.warnings
        );
    }
}

#[test]
fn a_bad_project_root_with_the_sandbox_off_stays_off() {
    let tmp = tempfile::tempdir().unwrap();
    let ctl = ctl(&tmp, &mode(SandboxMode::Off));
    let out = compute(
        &ctl,
        &tmp.path().join("gone"),
        &tmp.path().join("t"),
        None,
        None,
    );
    assert!(!out.policy.is_enforced());
    assert_eq!(out.status.warnings.len(), 1);
}

#[test]
fn a_failing_re_resolution_keeps_the_previous_policy_with_one_warning() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    std::fs::create_dir(&project).unwrap();
    let ctl = ctl(&tmp, &mode(SandboxMode::Strict));
    let private = tmp.path().join("private");
    let first = compute(&ctl, &project, &private, None, None);
    std::fs::remove_dir(&project).unwrap();

    let second = compute(
        &ctl,
        &project,
        &private,
        Some(first.policy.clone()),
        Some(first.status.clone()),
    );
    assert!(second.resolved);
    assert_eq!(second.policy, first.policy);
    assert_eq!(second.status.warnings.len(), 1);

    let third = compute(
        &ctl,
        &project,
        &private,
        Some(second.policy.clone()),
        Some(second.status.clone()),
    );
    assert_eq!(
        third.status.warnings.len(),
        1,
        "the warning does not pile up"
    );
}

#[test]
fn approve_and_revoke_are_persisted_and_survive_a_new_daemon() {
    let tmp = tempfile::tempdir().unwrap();
    let project = canonical(tmp.path());
    let first = ctl(&tmp, &SandboxConfig::default());
    first.approve(&project, "abc").unwrap();
    let file = Paths::under(tmp.path()).sandbox_consent_file();
    assert!(
        ConsentStore::load(&file)
            .unwrap()
            .is_approved(&project, "abc")
    );

    let second = ctl(&tmp, &SandboxConfig::default());
    assert!(second.consent.lock().unwrap().is_approved(&project, "abc"));
    second.revoke(&project).unwrap();
    assert!(
        !ConsentStore::load(&file)
            .unwrap()
            .is_approved(&project, "abc")
    );
    second.revoke(&project).unwrap();
}

#[test]
fn a_decision_of_another_daemon_is_not_overwritten() {
    let tmp = tempfile::tempdir().unwrap();
    let a = ctl(&tmp, &SandboxConfig::default());
    let b = ctl(&tmp, &SandboxConfig::default());
    a.approve(Path::new("/p/one"), "one").unwrap();
    b.approve(Path::new("/p/two"), "two").unwrap();
    let store = ConsentStore::load(&Paths::under(tmp.path()).sandbox_consent_file()).unwrap();
    assert!(store.is_approved(Path::new("/p/one"), "one"));
    assert!(store.is_approved(Path::new("/p/two"), "two"));
}

#[test]
fn startup_sweeps_the_tmp_dirs_of_a_previous_run() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    let stale = paths.sandbox_tmp_base().join("old-session");
    std::fs::create_dir_all(stale.join("sub")).unwrap();
    std::fs::write(stale.join("sub/file"), "x").unwrap();
    let _ctl = ctl(&tmp, &SandboxConfig::default());
    assert!(!stale.exists());
}

#[test]
fn the_degraded_notice_names_the_cause_and_the_way_out() {
    let (level, text) = degraded_notice(&SandboxDegraded {
        reason: "no bwrap".into(),
        commands_refused: false,
    });
    assert_eq!(level, ToastLevel::Warn);
    assert!(
        text.contains("no bwrap") && text.contains("unconfined") && text.contains("file tools")
    );
    let (level, text) = degraded_notice(&SandboxDegraded {
        reason: "no bwrap".into(),
        commands_refused: true,
    });
    assert_eq!(level, ToastLevel::Error);
    assert!(text.contains("refuses") && text.contains("sandbox.mode"));
}

#[cfg(unix)]
#[test]
fn only_the_configured_cli_and_endpoint_are_visible_to_strict_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let ctl = ctl(&tmp, &mode(SandboxMode::Strict));
    let project = tmp.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let root = canonical(tmp.path());
    let socket = root.join("custom.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let exe = root.join(".local/bin/pled");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, "").unwrap();
    ctl.cli.get_or_init(|| mcp::SessionCli {
        socket: socket.clone(),
        exe: exe.clone(),
    });
    let outcome = compute(&ctl, &project, &root.join("private"), None, None);
    let policy = ctl.for_session(outcome).policy;
    assert_eq!(policy.daemon_socket.as_ref(), Some(&socket));
    for path in [&exe, &socket] {
        assert!(policy.read_only_roots.contains(path));
        assert!(policy.denied_write.contains(path));
        assert!(
            !policy
                .read_only_roots
                .contains(&path.parent().unwrap().to_owned())
        );
    }
    assert!(
        !policy
            .read_only_roots
            .contains(&Paths::under(&root).socket_path())
    );
}

#[cfg(windows)]
#[test]
fn switching_to_strict_cannot_keep_a_bare_launch_if_resolution_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let ctl = ctl(&tmp, &SandboxConfig::default());
    let private = tmp.path().join("private");
    let first = compute(&ctl, tmp.path(), &private, None, None);
    assert!(first.resolved);
    ctl.set_config(&mode(SandboxMode::Strict));
    let out = compute(
        &ctl,
        &tmp.path().join("gone"),
        &private,
        Some(first.policy),
        Some(first.status),
    );
    assert!(out.policy.os_sandbox_required());
    assert!(out.policy.writable_roots.is_empty());
}

#[cfg(unix)]
#[test]
fn proxy_sockets_are_per_session_and_inside_the_runtime_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let ctl = ctl(&tmp, &SandboxConfig::default());
    let a = ctl.proxy_socket(&SessionId::new("pled-aaaa"));
    let b = ctl.proxy_socket(&SessionId::new("pled-bbbb"));
    assert_ne!(a, b);
    assert!(a.starts_with(Paths::under(tmp.path()).runtime_dir));
    assert!(a.as_os_str().len() < 100);
}
