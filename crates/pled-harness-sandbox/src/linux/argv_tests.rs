use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use pled_harness_types::{NetworkPolicy, SandboxPolicy};

use super::argv::{ArgvInput, build_argv};
use crate::testkit::{Fixture, config};
use crate::wrap::NetBridge;

fn build(
    fx: &Fixture,
    policy: &SandboxPolicy,
    bridge: Option<&NetBridge>,
    links: &[(PathBuf, PathBuf)],
) -> Vec<String> {
    let args = [OsString::from("-c"), OsString::from("echo hi")];
    build_argv(&ArgvInput {
        policy,
        cwd: &fx.proj,
        home: Some(&fx.home),
        root_links: links,
        bridge,
        program: OsStr::new("sh"),
        args: &args,
    })
    .into_iter()
    .map(|a| a.to_string_lossy().into_owned())
    .collect()
}

fn p(path: &Path) -> String {
    path.display().to_string()
}

/// Index of the first occurrence of the contiguous `seq`.
fn find(args: &[String], seq: &[&str]) -> Option<usize> {
    args.windows(seq.len())
        .position(|w| w.iter().zip(seq).all(|(a, b)| a == b))
}

fn has(args: &[String], seq: &[&str]) -> bool {
    find(args, seq).is_some()
}

fn default_policy(fx: &Fixture) -> SandboxPolicy {
    fx.resolve(&config("default")).policy
}

fn strict_policy(fx: &Fixture) -> SandboxPolicy {
    fx.resolve(&config("strict")).policy
}

#[test]
fn default_mode_layout() {
    let fx = Fixture::new();
    std::fs::write(fx.home.join(".netrc"), "machine x").unwrap();
    let policy = default_policy(&fx);
    let args = build(&fx, &policy, None, &[]);

    for flag in [
        "--die-with-parent",
        "--new-session",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
    ] {
        assert!(args.iter().any(|a| a == flag), "{flag} missing");
    }
    assert!(has(&args, &["--cap-drop", "ALL"]));
    assert!(has(&args, &["--ro-bind", "/", "/"]));
    assert!(has(&args, &["--dev", "/dev"]));
    assert!(has(&args, &["--proc", "/proc"]));
    assert!(
        !args.iter().any(|a| a == "--unshare-net"),
        "network is full"
    );

    // Writable roots that exist are bound rw, after the private /tmp.
    let tmpfs = find(&args, &["--tmpfs", "/tmp"]).unwrap();
    let proj = find(&args, &["--bind", &p(&fx.proj), &p(&fx.proj)]).unwrap();
    assert!(tmpfs < proj, "binds under /tmp must follow the tmpfs");
    assert!(has(&args, &["--bind", &p(&fx.tmp), &p(&fx.tmp)]));
    assert!(has(
        &args,
        &[
            "--bind",
            &p(&fx.home.join(".cargo/registry")),
            &p(&fx.home.join(".cargo/registry"))
        ]
    ));
    // A cache nobody created is skipped, not created.
    assert!(!args.contains(&p(&fx.home.join(".npm"))));
    // The home directory itself is not a writable root and not mounted separately.
    assert!(!has(&args, &["--bind", &p(&fx.home), &p(&fx.home)]));
    assert!(
        !has(&args, &["--tmpfs", &p(&fx.home)]),
        "default keeps the home visible"
    );

    // Protected carve-out: read-only over the writable project.
    let hooks = fx.proj.join(".git/hooks");
    let hooks_at = find(&args, &["--ro-bind", &p(&hooks), &p(&hooks)]).unwrap();
    assert!(hooks_at > proj);

    // Denied dir: tmpfs + remount-ro; denied file: /dev/null; absent entry: nothing.
    let ssh = fx.home.join(".ssh");
    let tmpfs_ssh = find(&args, &["--tmpfs", &p(&ssh)]).unwrap();
    assert_eq!(
        args[tmpfs_ssh + 2..tmpfs_ssh + 4],
        ["--remount-ro", &p(&ssh)]
    );
    let netrc = fx.home.join(".netrc");
    assert!(has(&args, &["--dev-bind", "/dev/null", &p(&netrc)]));
    assert!(!args.contains(&p(&fx.home.join(".kube"))));

    for name in ["TMPDIR", "TMP", "TEMP"] {
        assert!(has(&args, &["--setenv", name, &p(&fx.tmp)]), "{name}");
    }
    assert!(has(&args, &["--chdir", &p(&fx.proj)]));
    let tail: Vec<_> = args.iter().rev().take(4).rev().cloned().collect();
    assert_eq!(tail, ["--", "sh", "-c", "echo hi"]);
}

#[test]
fn private_tmp_is_size_capped_tmpfs() {
    let fx = Fixture::new();
    let args = build(&fx, &default_policy(&fx), None, &[]);
    let size = find(&args, &["--size"]).unwrap();
    assert_eq!(args[size + 2], "--tmpfs");
    assert_eq!(args[size + 3], "/tmp");
    assert!(args[size + 1].parse::<u64>().unwrap() > 0);
}

#[test]
fn strict_mode_layout() {
    let fx = Fixture::new();
    let policy = strict_policy(&fx);
    let links = [(PathBuf::from("/bin"), PathBuf::from("usr/bin"))];
    let args = build(&fx, &policy, None, &links);

    assert!(
        !has(&args, &["--ro-bind", "/", "/"]),
        "strict starts from an empty root"
    );
    let home_tmpfs = find(&args, &["--tmpfs", &p(&fx.home)]).unwrap();
    // Every existing read-only root is bound read-only; the home tmpfs is under them.
    let some_root = policy
        .read_only_roots
        .iter()
        .find(|r| r.is_dir())
        .expect("a system root exists on the test host");
    let root_at = find(&args, &["--ro-bind", &p(some_root), &p(some_root)]).unwrap();
    assert!(home_tmpfs < root_at || !some_root.starts_with(&fx.home));
    assert!(has(&args, &["--symlink", "usr/bin", "/bin"]));
    assert!(has(&args, &["--bind", &p(&fx.proj), &p(&fx.proj)]));
    // ~/.ssh is not mounted at all in strict mode: no mask is needed or created.
    assert!(!args.contains(&p(&fx.home.join(".ssh"))));
    assert!(has(&args, &["--tmpfs", "/tmp"]));
    assert!(
        has(&args, &["--unshare-net"]),
        "strict network defaults to off"
    );
}

#[test]
fn strict_masks_denied_paths_inside_visible_roots() {
    let fx = Fixture::new();
    let mut policy = strict_policy(&fx);
    let secret = fx.proj.join("secret");
    std::fs::create_dir(&secret).unwrap();
    std::fs::write(fx.proj.join("key.pem"), "k").unwrap();
    policy.denied_read = vec![secret.clone(), fx.proj.join("key.pem")];
    let args = build(&fx, &policy, None, &[]);
    assert!(has(&args, &["--tmpfs", &p(&secret)]));
    assert!(has(
        &args,
        &["--dev-bind", "/dev/null", &p(&fx.proj.join("key.pem"))]
    ));
}

#[test]
fn network_flags_per_policy() {
    let fx = Fixture::new();
    let mut policy = default_policy(&fx);
    let net = |policy: &SandboxPolicy| {
        build(&fx, policy, None, &[])
            .iter()
            .any(|a| a == "--unshare-net")
    };
    policy.network = NetworkPolicy::Full;
    assert!(!net(&policy));
    policy.network = NetworkPolicy::Blocked;
    assert!(net(&policy));
    policy.network = NetworkPolicy::Allowlist(vec!["example.com".into()]);
    assert!(net(&policy));
}

#[test]
fn allowlist_bridge_wraps_the_program_and_sets_proxy_env() {
    let fx = Fixture::new();
    let mut policy = default_policy(&fx);
    policy.network = NetworkPolicy::Allowlist(vec!["example.com".into()]);
    let bridge = NetBridge::new(fx.base.join("run/proxy.sock"), fx.base.join("bin/pled"));
    let args = build(&fx, &policy, Some(&bridge), &[]);

    assert!(has(&args, &["--ro-bind", &p(&bridge.exe), &p(&bridge.exe)]));
    assert!(has(
        &args,
        &["--bind", &p(&bridge.socket), &p(&bridge.socket)]
    ));
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "https_proxy"] {
        assert!(
            has(&args, &["--setenv", name, "http://127.0.0.1:3128"]),
            "{name}"
        );
    }
    assert!(has(
        &args,
        &["--setenv", "NO_PROXY", "localhost,127.0.0.1,::1"]
    ));
    let dashes = find(&args, &["--", &p(&bridge.exe), "sandbox-bridge"]).unwrap();
    assert_eq!(
        args[dashes + 3..],
        [
            "--socket",
            &p(&bridge.socket),
            "--port",
            "3128",
            "--",
            "sh",
            "-c",
            "echo hi"
        ]
    );
}

#[test]
fn no_proxy_env_without_a_bridge() {
    let fx = Fixture::new();
    let args = build(&fx, &default_policy(&fx), None, &[]);
    assert!(!args.iter().any(|a| a.contains("PROXY")));
    assert!(!args.iter().any(|a| a == "sandbox-bridge"));
}

#[test]
fn an_absent_git_config_and_hooks_are_stubbed_read_only_but_other_absent_paths_are_not() {
    let fx = Fixture::new();
    std::fs::remove_dir_all(fx.proj.join(".git/hooks")).unwrap();
    let policy = default_policy(&fx);
    let args = build(&fx, &policy, None, &[]);
    let config = p(&fx.proj.join(".git/config"));
    let hooks = p(&fx.proj.join(".git/hooks"));
    assert!(
        has(&args, &["--dev-bind", "/dev/null", &config]),
        "{args:?}"
    );
    assert!(has(&args, &["--tmpfs", &hooks]) && has(&args, &["--remount-ro", &hooks]));
    for skipped in [".git/config.worktree", ".pled/sandbox.toml"] {
        assert!(!args.contains(&p(&fx.proj.join(skipped))), "{skipped}");
    }
}

#[test]
fn a_project_without_git_gets_no_stubs() {
    let fx = Fixture::new();
    std::fs::remove_dir_all(fx.proj.join(".git")).unwrap();
    let args = build(&fx, &default_policy(&fx), None, &[]);
    assert!(!args.iter().any(|a| a.contains("/.git")), "{args:?}");
}

#[test]
fn a_host_socket_is_masked_like_a_secret_file_unless_its_preset_is_on() {
    let fx = Fixture::new();
    let runtime = fx.base.join("run-user");
    std::fs::create_dir_all(&runtime).unwrap();
    let docker = runtime.join("docker.sock");
    std::fs::write(&docker, "").unwrap(); // a plain file stands in for the socket
    let mut env = fx.env();
    env.vars
        .insert("XDG_RUNTIME_DIR".into(), runtime.display().to_string());

    let masked = fx
        .resolve_with(
            &config("default"),
            &crate::consent::ConsentStore::default(),
            &env,
        )
        .policy;
    assert!(has(
        &build(&fx, &masked, None, &[]),
        &["--dev-bind", "/dev/null", &p(&docker)]
    ));

    let mut cfg = config("default");
    cfg.presets.docker = true;
    let open = fx
        .resolve_with(&cfg, &crate::consent::ConsentStore::default(), &env)
        .policy;
    assert!(!build(&fx, &open, None, &[]).contains(&p(&docker)));
}
