//! Real bwrap runs. A nested container can allow every namespace but forbid
//! a fresh procfs. Exercise the same policy mounts there with an empty /proc;
//! the production wrapper must still refuse strict commands on that host.

use std::process::Command;

use pled_harness_types::{NetworkPolicy, SandboxPolicy};

use crate::os_status::OsSandboxStatus;
use crate::testkit::{Fixture, config};
use crate::wrap::{WrapError, probe_os_sandbox, wrap_command};

fn nested_proc_denied() -> bool {
    matches!(&super::probe::probe().1, OsSandboxStatus::Unavailable { reason }
        if reason.contains("mount proc"))
}

fn available() -> bool {
    match probe_os_sandbox() {
        OsSandboxStatus::Available => true,
        OsSandboxStatus::Unavailable { .. } if nested_proc_denied() => {
            eprintln!("Live bwrap: nested procfs denied, using empty read-only /proc");
            true
        }
        OsSandboxStatus::Unavailable { reason } => {
            eprintln!("SKIPPED live bwrap test: {reason}");
            false
        }
    }
}

fn with_empty_proc(fx: &Fixture, policy: &SandboxPolicy, cmd: &Command) -> Command {
    use super::argv::{ArgvInput, build_argv, host_root_links};

    let mut args = build_argv(&ArgvInput {
        policy,
        cwd: &fx.proj,
        home: Some(&fx.home),
        root_links: &host_root_links(),
        bridge: None,
        program: cmd.get_program(),
        args: &cmd.get_args().map(ToOwned::to_owned).collect::<Vec<_>>(),
    });
    let pos = args.iter().position(|a| a == "--proc").expect("proc mount");
    assert_eq!(args[pos + 1], "/proc");
    args[pos] = "--tmpfs".into();
    args.splice(pos + 2..pos + 2, ["--remount-ro".into(), "/proc".into()]);
    let mut bwrap = Command::new(super::probe::probe().0.as_ref().expect("probed bwrap"));
    bwrap.args(args).current_dir(&fx.proj);
    crate::wrap::scrub_loader_env(&mut bwrap);
    bwrap
}

/// Runs `script` in the sandbox; `(success, stdout)`.
fn run(fx: &Fixture, policy: &SandboxPolicy, script: &str) -> (bool, String) {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(script).current_dir(&fx.proj);
    let mut wrapped = if nested_proc_denied() {
        with_empty_proc(fx, policy, &cmd)
    } else {
        wrap_command(policy, None, cmd).expect("wrap")
    };
    let out = wrapped.env("FOO", "bar").output().expect("spawn");
    assert!(
        !out.stderr.starts_with(b"bwrap:"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn default_confines_writes_and_hides_secrets() {
    if !available() {
        return;
    }
    // The host's /tmp is hidden even in default mode. Test the read-only
    // host tree outside it, and the private /tmp independently below.
    let fx = Fixture::new_in(&std::env::current_dir().unwrap());
    let policy = fx.resolve(&config("default")).policy;
    let outside = fx.outside.display();
    let home = fx.home.display();

    let (ok, out) = run(&fx, &policy, "echo hi > created && echo $FOO && pwd");
    assert!(ok, "project is writable");
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        ["bar", &fx.proj.display().to_string()]
    );
    assert!(fx.proj.join("created").exists());

    let (ok, _) = run(&fx, &policy, &format!("echo hi > {outside}/x"));
    assert!(
        !ok && !fx.outside.join("x").exists(),
        "outside is read-only"
    );
    let (_, out) = run(&fx, &policy, &format!("cat {outside}/data.txt"));
    assert_eq!(out, "data", "default reads everywhere");

    let (_, out) = run(
        &fx,
        &policy,
        &format!("cat {home}/.ssh/id_rsa; ls {home}/.ssh"),
    );
    assert!(out.is_empty(), "secrets look empty, got {out:?}");
    let (ok, _) = run(&fx, &policy, &format!("echo x > {home}/.ssh/new"));
    assert!(!ok, "the masked dir is not writable");

    let (ok, _) = run(&fx, &policy, "echo x > .git/hooks/pre-commit");
    assert!(!ok, ".git/hooks is protected");
    let (ok, _) = run(&fx, &policy, "echo x > .git/other");
    assert!(ok, "the rest of .git is writable");

    let (_, out) = run(&fx, &policy, "echo $TMPDIR; echo x > /tmp/t && ls /tmp");
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [fx.tmp.display().to_string().as_str(), "t"]
    );
    assert!(!std::path::Path::new("/tmp/t").exists());
}

#[test]
fn blocked_network_leaves_only_loopback() {
    if !available() {
        return;
    }
    let fx = Fixture::new();
    let mut policy = fx.resolve(&config("default")).policy;
    policy.network = NetworkPolicy::Blocked;
    // A read-only bind of the host's /sys still lists the host's interfaces.
    // Ask this network namespace via netlink when procfs is unavailable.
    let probe = if nested_proc_denied() {
        "ip -o link show | cut -d: -f2"
    } else {
        "tail -n +3 /proc/net/dev | cut -d: -f1"
    };
    let (ok, out) = run(&fx, &policy, probe);
    assert!(ok);
    assert_eq!(out.trim(), "lo");
}

#[test]
fn strict_hides_everything_not_listed() {
    if !available() {
        return;
    }
    let fx = Fixture::new();
    let policy = fx.resolve(&config("strict")).policy;
    let home = fx.home.display();
    let outside = fx.outside.display();

    let (ok, _) = run(&fx, &policy, "echo hi > created");
    assert!(ok);
    let (ok, _) = run(&fx, &policy, &format!("cat {outside}/data.txt"));
    assert!(!ok, "outside the project is not visible");
    let (ok, out) = run(&fx, &policy, &format!("ls -A {home}"));
    // The fixture has a writable Rust cache. Only its ancestor is visible.
    assert!(
        ok && out.trim() == ".cargo",
        "unexpected home entries: {out:?}"
    );
    assert!(run(&fx, &policy, &format!("test -d {home}/.cargo/registry")).0);
    let (ok, _) = run(&fx, &policy, "ls /etc/passwd /usr/bin/env");
    assert!(ok, "system dirs stay visible");
}

#[test]
fn project_approval_and_revoke_match_file_tool_access() {
    use crate::{Access, ConsentStore, check_path};
    if !available() {
        return;
    }
    let fx = Fixture::new();
    fx.write_project_file("allow_write = ['../outside']\ndeny_write = ['.git/hooks']");
    let cfg = config("strict");
    let mut store = ConsentStore::default();
    let initial = fx.resolve(&cfg);
    let pending = initial.pending_consent.unwrap();
    let target = fx.outside.join("granted");
    for approved in [false, true, false] {
        if approved {
            pending.approve_in(&mut store);
        } else {
            store.revoke(&fx.proj);
        }
        let policy = fx.resolve_with(&cfg, &store, &fx.env()).policy;
        assert_eq!(
            check_path(&policy, &target, Access::Write).is_ok(),
            approved
        );
        assert_eq!(
            run(&fx, &policy, &format!("echo yes > {}", target.display())).0,
            approved
        );
        assert!(check_path(&policy, &fx.proj.join(".git/hooks/x"), Access::Write).is_err());
        assert!(!run(&fx, &policy, "echo no > .git/hooks/x").0);
    }
    assert_eq!(std::fs::read_to_string(target).unwrap(), "yes\n");
}

#[test]
fn strict_read_grant_and_nested_denies_match_file_tools() {
    use crate::{Access, ConsentStore, check_path};
    if !available() {
        return;
    }
    let fx = Fixture::new_in(&std::env::current_dir().unwrap());
    fx.write_project_file(
        "allow_read = ['../outside']\ndeny_read = ['private']\ndeny_write = ['locked']",
    );
    std::fs::write(fx.proj.join("private"), "private").unwrap();
    std::fs::write(fx.proj.join("locked"), "locked").unwrap();
    let cfg = config("strict");
    let mut store = ConsentStore::default();
    let pending = fx.resolve(&cfg).pending_consent.unwrap();
    let data = fx.outside.join("data.txt");
    for approved in [false, true, false] {
        if approved {
            pending.approve_in(&mut store);
        } else {
            store.revoke(&fx.proj);
        }
        let policy = fx.resolve_with(&cfg, &store, &fx.env()).policy;
        assert_eq!(check_path(&policy, &data, Access::Read).is_ok(), approved);
        assert_eq!(
            run(&fx, &policy, "cat ../outside/data.txt").1,
            if approved { "data" } else { "" }
        );
        assert!(check_path(&policy, &data, Access::Write).is_err());
        assert!(!run(&fx, &policy, "echo x > ../outside/data.txt").0);
        assert!(check_path(&policy, &fx.proj.join("private"), Access::Read).is_err());
        assert!(run(&fx, &policy, "cat private").1.is_empty());
        assert!(check_path(&policy, &fx.proj.join("locked"), Access::Write).is_err());
        assert!(!run(&fx, &policy, "echo x > locked").0);
        assert_eq!(run(&fx, &policy, "cat locked").1, "locked");
    }
}

#[test]
fn strict_mounts_only_the_granted_read_tree_below_private_tmp() {
    use crate::{Access, check_path};
    if !available() {
        return;
    }
    let fx = Fixture::new_in(std::path::Path::new("/tmp"));
    let mut cfg = config("strict");
    cfg.allow_read.push(fx.outside.display().to_string());
    let policy = fx.resolve(&cfg).policy;
    let file = fx.outside.join("data.txt");
    std::fs::write(fx.base.join("sibling"), "hidden").unwrap();
    assert!(check_path(&policy, &file, Access::Read).is_ok());
    assert!(check_path(&policy, &file, Access::Write).is_err());
    assert_eq!(run(&fx, &policy, "cat ../outside/data.txt").1, "data");
    assert!(!run(&fx, &policy, "echo x > ../outside/data.txt").0);
    assert!(run(&fx, &policy, "test ! -e ../sibling").0);
}

#[test]
fn deny_read_above_read_and_write_roots_excludes_both_subtrees() {
    use crate::{Access, check_path};
    if !available() {
        return;
    }
    let fx = Fixture::new_in(&std::env::current_dir().unwrap());
    let read = fx.outside.join("read");
    let write = fx.outside.join("write");
    for dir in [&read, &write] {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("data"), "secret").unwrap();
    }
    let mut cfg = config("strict");
    cfg.allow_read.push(read.display().to_string());
    cfg.allow_write.push(write.display().to_string());
    // A read-only carve-out must not bind a file back into a hidden tree.
    fx.write_project_file("deny_read = ['../outside']\ndeny_write = ['../outside/write/data']");
    let policy = fx.resolve(&cfg).policy;
    for dir in [&read, &write] {
        assert!(check_path(&policy, &dir.join("data"), Access::Read).is_err());
    }
    assert!(check_path(&policy, &write.join("new"), Access::Write).is_err());
    assert!(
        run(
            &fx,
            &policy,
            "test ! -e ../outside/read && test ! -e ../outside/write"
        )
        .0
    );
    assert!(!run(&fx, &policy, "echo x > ../outside/write/new").0);
}

#[test]
fn deny_write_above_a_grant_keeps_only_the_child_readable() {
    use crate::{Access, check_path};
    if !available() {
        return;
    }
    let fx = Fixture::new_in(std::path::Path::new("/tmp"));
    let child = fx.outside.join("allowed");
    std::fs::create_dir(&child).unwrap();
    let file = child.join("data");
    std::fs::write(&file, "readable").unwrap();
    fx.write_project_file("deny_write = ['../outside']");
    for mode in ["strict", "default"] {
        let mut cfg = config(mode);
        cfg.allow_write.push(child.display().to_string());
        let policy = fx.resolve(&cfg).policy;
        assert!(check_path(&policy, &file, Access::Read).is_ok());
        assert!(check_path(&policy, &file, Access::Write).is_err());
        assert_eq!(
            run(&fx, &policy, "cat ../outside/allowed/data").1,
            "readable"
        );
        assert!(!run(&fx, &policy, "echo x > ../outside/allowed/data").0);
        assert!(!run(&fx, &policy, "echo x > ../outside/allowed/new").0);
        assert!(
            run(&fx, &policy, "test ! -e ../outside/data.txt").0,
            "{mode}"
        );
    }
}

#[test]
fn off_mode_is_not_wrapped() {
    let fx = Fixture::new();
    let policy = SandboxPolicy::off(fx.proj.clone(), fx.tmp.clone());
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg("true");
    let wrapped = wrap_command(&policy, None, cmd).unwrap();
    assert_eq!(wrapped.get_program(), "sh");
}

#[test]
fn allowlist_without_a_proxy_is_refused() {
    if !available() {
        return;
    }
    let fx = Fixture::new();
    let mut policy = fx.resolve(&config("strict")).policy;
    policy.network = NetworkPolicy::Allowlist(vec!["example.com".into()]);
    let err = wrap_command(&policy, None, Command::new("true")).unwrap_err();
    if nested_proc_denied() {
        assert!(matches!(err, WrapError::Unavailable { .. }));
    } else {
        assert!(matches!(err, WrapError::ProxyMissing));
    }
}
