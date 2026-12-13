//! Real `sandbox-exec` runs; only on macOS, and skipped (with the reason
//! printed) where pled already runs inside a Seatbelt sandbox.

use std::process::Command;

use pled_harness_types::{NetworkPolicy, SandboxPolicy};

use crate::os_status::OsSandboxStatus;
use crate::testkit::{Fixture, config};
use crate::wrap::{WrapError, probe_os_sandbox, wrap_command};

fn available() -> bool {
    match probe_os_sandbox() {
        OsSandboxStatus::Available => true,
        OsSandboxStatus::Unavailable { reason } => {
            eprintln!("SKIPPED live Seatbelt test: {reason}");
            false
        }
    }
}

/// Runs `script` in the sandbox; `(success, stdout)`.
fn run(fx: &Fixture, policy: &SandboxPolicy, script: &str) -> (bool, String) {
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(script)
        .current_dir(&fx.proj)
        .env("FOO", "bar");
    let out = wrap_command(policy, None, cmd)
        .expect("wrap")
        .output()
        .expect("spawn");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

/// A fixture outside the user's system temp dir, which `default` mode makes
/// writable (`/var/folders/../T` is where `std::env::temp_dir()` points).
fn fixture() -> Fixture {
    Fixture::new_in(std::path::Path::new("/tmp"))
}

/// The default-mode policy of a fixture on this host (macOS lists, not Linux's).
fn resolved(fx: &Fixture, mode: &str) -> SandboxPolicy {
    let mut env = fx.env();
    env.os = crate::resolve::HostOs::Macos;
    fx.resolve_with(
        &config(mode),
        &crate::consent::ConsentStore::default(),
        &env,
    )
    .policy
}

#[test]
fn default_confines_writes_and_hides_secrets() {
    if !available() {
        return;
    }
    let fx = fixture();
    let policy = resolved(&fx, "default");
    let outside = fx.outside.display();
    let home = fx.home.display();

    let (ok, out) = run(&fx, &policy, "echo hi > created && echo $FOO && pwd -P");
    assert!(ok, "project is writable");
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        ["bar", &fx.proj.display().to_string()]
    );

    let (ok, _) = run(&fx, &policy, &format!("echo hi > {outside}/x"));
    assert!(
        !ok && !fx.outside.join("x").exists(),
        "outside is read-only"
    );
    let (ok, out) = run(&fx, &policy, &format!("cat {outside}/data.txt"));
    assert!(ok && out == "data", "default reads everywhere, got {out:?}");

    let (ok, out) = run(&fx, &policy, &format!("cat {home}/.ssh/id_rsa"));
    assert!(!ok && out.is_empty(), "secrets are unreadable, got {out:?}");
    let (ok, _) = run(&fx, &policy, &format!("echo x > {home}/.ssh/new"));
    assert!(!ok);

    let (ok, _) = run(&fx, &policy, "echo x > .git/hooks/pre-commit");
    assert!(!ok, ".git/hooks is protected");
    let (ok, _) = run(&fx, &policy, "mv .git .git2");
    assert!(!ok, "its ancestor cannot be renamed away");
    let (ok, _) = run(&fx, &policy, "echo x > .git/other");
    assert!(ok, "the rest of .git is writable");

    let (ok, out) = run(
        &fx,
        &policy,
        "echo $TMPDIR; echo x > $TMPDIR/t && ls $TMPDIR",
    );
    assert!(ok);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [fx.tmp.display().to_string().as_str(), "t"]
    );
    let (ok, _) = run(&fx, &policy, "d=$(mktemp -d) && touch $d/x && rm -r $d");
    assert!(ok, "mktemp (the system temp dir) works in default mode");
    let (ok, _) = run(&fx, &policy, "echo x > /tmp/pled-seatbelt-test");
    assert!(!ok && !std::path::Path::new("/tmp/pled-seatbelt-test").exists());
}

#[test]
fn strict_hides_everything_not_listed() {
    if !available() {
        return;
    }
    let fx = fixture();
    let policy = resolved(&fx, "strict");
    let home = fx.home.display();
    let outside = fx.outside.display();

    let (ok, _) = run(&fx, &policy, "echo hi > created");
    assert!(ok, "the project is writable");
    let (ok, out) = run(
        &fx,
        &policy,
        "pwd -P && ls -d /usr/bin/env /bin/sh /etc/hosts",
    );
    assert!(ok, "system dirs stay visible, got {out:?}");
    let (ok, _) = run(&fx, &policy, &format!("cat {outside}/data.txt"));
    assert!(!ok, "outside the project is not visible");
    let (ok, _) = run(&fx, &policy, &format!("ls {home}"));
    assert!(!ok, "home is hidden");
    let (ok, _) = run(&fx, &policy, &format!("echo x > {outside}/x"));
    assert!(!ok);

    // The developer-tool shims (`/usr/bin/git`) need the active developer dir.
    if Command::new("/usr/bin/git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let (ok, out) = run(&fx, &policy, "/usr/bin/git --version 2>&1");
        assert!(ok, "git shim in strict mode: {out:?}");
    }
    let (ok, _) = run(&fx, &policy, "d=$(mktemp -d) && rmdir $d");
    assert!(!ok, "the system temp dir stays closed in strict mode");
}

#[test]
fn approved_access_and_denies_match_file_tools_until_revoke() {
    use crate::{Access, ConsentStore, check_path};
    if !available() {
        return;
    }
    let fx = fixture();
    let mut env = fx.env();
    env.os = crate::HostOs::Macos;
    fx.write_project_file("allow_write = ['../outside']\ndeny_write = ['../outside/data.txt']");
    let cfg = config("strict");
    let mut store = ConsentStore::default();
    let pending = fx.resolve_with(&cfg, &store, &env).pending_consent.unwrap();
    let granted = fx.outside.join("granted");
    let locked = fx.outside.join("data.txt");
    for approved in [false, true, false] {
        if approved {
            pending.approve_in(&mut store);
        } else {
            store.revoke(&fx.proj);
        }
        let policy = fx.resolve_with(&cfg, &store, &env).policy;
        assert_eq!(
            check_path(&policy, &granted, Access::Write).is_ok(),
            approved
        );
        assert_eq!(
            run(&fx, &policy, "echo yes > ../outside/granted").0,
            approved
        );
        assert_eq!(check_path(&policy, &locked, Access::Read).is_ok(), approved);
        assert_eq!(run(&fx, &policy, "cat ../outside/data.txt").0, approved);
        assert!(check_path(&policy, &locked, Access::Write).is_err());
        assert!(!run(&fx, &policy, "echo no > ../outside/data.txt").0);
    }
    assert_eq!(std::fs::read_to_string(locked).unwrap(), "data");
}

#[test]
fn blocked_network_refuses_connections() {
    if !available() {
        return;
    }
    let fx = fixture();
    let mut policy = resolved(&fx, "default");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let probe =
        format!("/usr/bin/nc -z -w 2 127.0.0.1 {port} >/dev/null 2>&1 && echo open || echo closed");
    let (_, out) = run(&fx, &policy, &probe);
    assert_eq!(out.trim(), "open", "default network is on");
    policy.network = NetworkPolicy::Blocked;
    let (_, out) = run(&fx, &policy, &probe);
    assert_eq!(out.trim(), "closed", "network = off");
}

#[test]
fn off_mode_is_not_wrapped() {
    let fx = fixture();
    let policy = SandboxPolicy::off(fx.proj.clone(), fx.tmp.clone());
    let wrapped = wrap_command(&policy, None, Command::new("sh")).unwrap();
    assert_eq!(wrapped.get_program(), "sh");
}

#[test]
fn allowlist_without_a_proxy_is_refused() {
    if !available() {
        return;
    }
    let fx = fixture();
    let mut policy = resolved(&fx, "default");
    policy.network = NetworkPolicy::Allowlist(vec!["example.com".into()]);
    let err = wrap_command(&policy, None, Command::new("true")).unwrap_err();
    assert!(matches!(err, WrapError::ProxyMissing));
}

/// A stand-in for `pled sandbox-bridge --socket S --port P -- cmd...`: only
/// the sandbox's network rules are under test here, not the relay.
fn fake_bridge_exe(fx: &Fixture) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let exe = fx.base.join("fake-pled");
    std::fs::write(&exe, "#!/bin/sh\nshift 6\nexec \"$@\"\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    exe
}

const TCP: &str = r#"use IO::Socket::INET; my $s = IO::Socket::INET->new(PeerAddr => "127.0.0.1", PeerPort => ($ARGV[0] eq "relay" ? ($ENV{ALL_PROXY} =~ /:(\d+)$/)[0] : $ARGV[0]), Timeout => 2); print $s ? "connected" : "fail: $!";"#;
const UNIX: &str = r#"use IO::Socket::UNIX; my $s = IO::Socket::UNIX->new(Peer => $ARGV[0]); print $s ? "connected" : "fail: $!";"#;

fn perl(fx: &Fixture, launch: &crate::wrap::SandboxLaunch, script: &str, arg: &str) -> String {
    let mut cmd = Command::new("/usr/bin/perl");
    cmd.args(["-e", script, arg]).current_dir(&fx.proj);
    let out = launch.wrap(cmd).expect("wrap").output().expect("spawn");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn allowlist_reaches_only_the_relay_port_and_the_proxy_socket() {
    use crate::wrap::{NetBridge, SandboxLaunch};
    use std::sync::Arc;

    if !available() {
        return;
    }
    let fx = fixture();
    let mut policy = resolved(&fx, "strict");
    policy.network = NetworkPolicy::Allowlist(vec!["example.com".into()]);
    let socket = fx.base.join("proxy.sock");
    let _proxy = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let other_socket = fx.base.join("other.sock");
    let _other = std::os::unix::net::UnixListener::bind(&other_socket).unwrap();
    let elsewhere = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let elsewhere_port = elsewhere.local_addr().unwrap().port().to_string();
    let launch = SandboxLaunch::new(
        Arc::new(policy),
        Some(NetBridge::new(socket.clone(), fake_bridge_exe(&fx))),
    );

    // Every wrapped command gets its own relay port, handed over in the proxy
    // variables: "relay" makes the script read it from there.
    assert_eq!(
        perl(&fx, &launch, TCP, "relay"),
        "fail: Connection refused",
        "the relay port is allowed (nobody listens here)"
    );
    assert_eq!(
        perl(&fx, &launch, TCP, &elsewhere_port),
        "fail: Operation not permitted",
        "any other loopback port is not"
    );
    assert_eq!(
        perl(&fx, &launch, UNIX, &socket.to_string_lossy()),
        "connected"
    );
    assert_eq!(
        perl(&fx, &launch, UNIX, &other_socket.to_string_lossy()),
        "fail: Operation not permitted",
        "only the proxy's own socket"
    );
}

#[test]
fn strict_permits_an_enabled_agent_but_not_its_neighbor() {
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;

    if !available() {
        return;
    }
    let fx = fixture();
    let agent = fx.base.join("agent.sock");
    let other = fx.base.join("other.sock");
    let _agent = UnixListener::bind(&agent).unwrap();
    let _other = UnixListener::bind(&other).unwrap();
    let mut env = fx.env();
    env.os = crate::HostOs::Macos;
    env.vars
        .insert("SSH_AUTH_SOCK".into(), agent.display().to_string());
    for enabled in [false, true] {
        let mut cfg = config("strict");
        cfg.presets.ssh_agent = enabled;
        let p = fx
            .resolve_with(&cfg, &crate::ConsentStore::default(), &env)
            .policy;
        let profile = super::profile::build_profile_with_env(&p, None, None, |key| {
            env.vars.get(key).map(PathBuf::from)
        });
        let connect = |path: &std::path::Path| {
            let out = Command::new("/usr/bin/sandbox-exec")
                .args(profile.args())
                .args(["/usr/bin/perl", "-e", UNIX])
                .arg(path)
                .current_dir(&fx.proj)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(connect(&agent) == "connected", enabled);
        assert_eq!(connect(&other), "fail: Operation not permitted");
    }
}

#[test]
fn full_network_allows_a_local_server_but_not_a_masked_socket() {
    if !available() {
        return;
    }
    let fx = fixture();
    let mut policy = resolved(&fx, "default");
    let masked = fx.home.join(".docker/run/docker.sock");
    std::fs::create_dir_all(masked.parent().unwrap()).unwrap();
    let _daemon = std::os::unix::net::UnixListener::bind(&masked).unwrap();
    policy.denied_read.push(masked.clone());
    let launch = crate::wrap::SandboxLaunch::new(std::sync::Arc::new(policy), None);

    let server = r#"use IO::Socket::INET; my $s = IO::Socket::INET->new(Listen => 1, LocalAddr => "127.0.0.1", LocalPort => 0); print $s ? "listening" : "fail: $!";"#;
    assert_eq!(perl(&fx, &launch, server, ""), "listening");
    assert_eq!(
        perl(&fx, &launch, UNIX, &masked.to_string_lossy()),
        "fail: Operation not permitted"
    );
}

#[test]
fn the_real_home_secrets_are_unreadable() {
    if !available() {
        return;
    }
    let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else {
        return;
    };
    let ssh = home.join(".ssh");
    let Ok(entries) = std::fs::read_dir(&ssh) else {
        eprintln!("SKIPPED: no readable {}", ssh.display());
        return;
    };
    let fx = fixture();
    let mut env = fx.env();
    env.home = home.clone();
    env.os = crate::resolve::HostOs::Macos;
    let policy = fx
        .resolve_with(
            &config("default"),
            &crate::consent::ConsentStore::default(),
            &env,
        )
        .policy;
    let (ok, out) = run(&fx, &policy, &format!("ls {}", ssh.display()));
    assert!(!ok && out.is_empty(), "~/.ssh is listable inside: {out:?}");
    if let Some(entry) = entries.flatten().find(|e| e.path().is_file()) {
        let (ok, out) = run(&fx, &policy, &format!("cat {}", entry.path().display()));
        assert!(!ok && out.is_empty(), "a key file is readable: {out:?}");
    }
}

#[test]
fn the_real_home_is_hidden_and_read_only_in_strict_mode() {
    if !available() {
        return;
    }
    let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else {
        return;
    };
    let Some(file) = std::fs::read_dir(&home)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_file() && std::fs::File::open(p).is_ok())
    else {
        eprintln!("SKIPPED: no readable file in {}", home.display());
        return;
    };
    let fx = fixture();
    let mut env = fx.env();
    env.home = home.clone();
    env.os = crate::resolve::HostOs::Macos;
    let consent = crate::consent::ConsentStore::default();
    let canary = home.join("pled-seatbelt-canary");
    for mode in ["default", "strict"] {
        let policy = fx.resolve_with(&config(mode), &consent, &env).policy;
        let (ok, _) = run(&fx, &policy, &format!("echo x > {}", canary.display()));
        assert!(!ok && !canary.exists(), "{mode}: the home is not writable");
        let (ok, out) = run(&fx, &policy, &format!("cat '{}'", file.display()));
        match mode {
            "strict" => assert!(
                !ok && out.is_empty(),
                "strict: {} is readable",
                file.display()
            ),
            _ => assert!(ok, "default reads the home outside the secrets"),
        }
    }
}
