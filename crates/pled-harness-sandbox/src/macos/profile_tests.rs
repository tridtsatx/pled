use std::path::{Path, PathBuf};

use pled_harness_types::{NetworkPolicy, SandboxPolicy};

use super::profile::{BridgeInput, Profile, build_profile};
use crate::testkit::{Fixture, config};

fn policy(fx: &Fixture, mode: &str) -> SandboxPolicy {
    fx.resolve(&config(mode)).policy
}

/// Keys of the parameters bound to `path`.
fn keys(profile: &Profile, path: &Path) -> Vec<String> {
    profile
        .params
        .iter()
        .filter(|(_, value)| value == path)
        .map(|(key, _)| key.clone())
        .collect()
}

/// The profile's lines that mention a parameter bound to `path`.
fn rules_for(profile: &Profile, path: &Path) -> Vec<String> {
    let keys = keys(profile, path);
    profile
        .text
        .lines()
        .filter(|line| {
            keys.iter()
                .any(|k| line.contains(&format!("(param \"{k}\")")))
        })
        .map(str::to_owned)
        .collect()
}

fn allows_socket(profile: &Profile, path: &Path) -> bool {
    rules_for(profile, path)
        .iter()
        .any(|rule| rule.starts_with("(allow network-outbound (remote unix-socket (literal "))
}

fn line_index(profile: &Profile, needle: &str) -> usize {
    profile
        .text
        .lines()
        .position(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle:?}"))
}

fn bridge<'a>(socket: &'a Path, exe: &'a Path) -> BridgeInput<'a> {
    BridgeInput {
        socket,
        exe,
        port: 41234,
    }
}

#[test]
fn default_reads_everywhere_writes_listed_roots_and_denies_last() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let profile = build_profile(&p, None, None);

    assert!(profile.text.starts_with("; Derived from OpenAI Codex"));
    assert!(profile.text.contains("(deny default)"));
    assert!(profile.text.lines().any(|l| l == "(allow file-read*)"));

    for root in [&fx.proj, &fx.tmp] {
        let rules = rules_for(&profile, root);
        assert!(
            rules.iter().any(|r| r.starts_with("(allow file-write*")),
            "{root:?} writable: {rules:?}"
        );
    }
    // The outsider is readable (default) but never named, so not writable.
    assert!(keys(&profile, &fx.outside).is_empty());

    let write = line_index(&profile, "(allow file-write* (subpath");
    let secret = line_index(&profile, "(deny file-read* file-write*");
    assert!(write < secret, "denies come after the allows");
}

#[test]
fn secrets_are_denied_for_files_and_sockets() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let profile = build_profile(&p, None, None);
    let ssh = std::fs::canonicalize(fx.home.join(".ssh")).unwrap();
    let rules = rules_for(&profile, &ssh);
    assert!(
        rules
            .iter()
            .any(|r| r.starts_with("(deny file-read* file-write* (subpath"))
    );
    assert!(
        rules
            .iter()
            .any(|r| r.starts_with("(deny network-outbound (remote unix-socket (subpath"))
    );
}

#[test]
fn protected_git_entries_and_their_ancestors() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let profile = build_profile(&p, None, None);

    let hooks = fx.proj.join(".git/hooks");
    assert!(
        rules_for(&profile, &hooks)
            .iter()
            .any(|r| r.starts_with("(deny file-write* (subpath")),
        ".git/hooks is read-only"
    );
    // Not renameable away: `.git` and the project directory itself.
    for ancestor in [fx.proj.join(".git"), fx.proj.clone()] {
        assert!(
            rules_for(&profile, &ancestor)
                .iter()
                .any(|r| r
                    .starts_with("(deny file-write-unlink (require-all (vnode-type DIRECTORY)")),
            "unlink of {ancestor:?} is denied"
        );
    }
}

#[test]
fn an_entry_whose_parent_is_missing_is_left_alone() {
    let fx = Fixture::new();
    std::fs::remove_dir_all(fx.proj.join(".git")).unwrap();
    let p = policy(&fx, "default");
    let profile = build_profile(&p, None, None);
    assert!(
        keys(&profile, &fx.proj.join(".git/hooks")).is_empty(),
        "git init must still work"
    );
    // The project file's parent exists: protected even though absent.
    let _ = std::fs::remove_file(fx.proj.join(".pled/sandbox.toml"));
    let profile = build_profile(&p, None, None);
    assert!(!keys(&profile, &fx.proj.join(".pled/sandbox.toml")).is_empty());
}

#[test]
fn strict_lists_the_visible_roots_and_hides_the_rest() {
    let fx = Fixture::new();
    let p = policy(&fx, "strict");
    let profile = build_profile(&p, None, None);

    assert!(
        !profile.text.lines().any(|l| l == "(allow file-read*)"),
        "no blanket read in strict mode"
    );
    assert!(!profile.text.contains("cfprefs"));
    let read = profile
        .text
        .lines()
        .find(|l| l.starts_with("(allow file-read* (subpath"))
        .expect("listed read rule");
    for root in &p.read_only_roots {
        let key = &keys(&profile, root)[0];
        assert!(read.contains(&format!("(param \"{key}\")")), "{root:?}");
    }
    assert!(
        rules_for(&profile, &fx.proj)
            .iter()
            .any(|r| r.starts_with("(allow file-read-metadata (path-ancestors")),
        "parents of a root can be stat'ed"
    );
    // Neither home nor the outsider is ever allowed.
    assert!(keys(&profile, &fx.outside).is_empty());
    assert!(
        rules_for(&profile, &fx.home)
            .iter()
            .all(|r| r.starts_with("(deny"))
    );
}

#[test]
fn network_modes() {
    let fx = Fixture::new();
    let mut p = policy(&fx, "default");

    let open = build_profile(&p, None, None).text;
    for rule in [
        "(allow network-outbound)",
        "(allow network-inbound)",
        "(allow network-bind)",
    ] {
        assert!(open.lines().any(|l| l == rule), "{rule}");
    }

    p.network = NetworkPolicy::Blocked;
    let blocked = build_profile(&p, None, None);
    for rule in [
        "(allow network-outbound)",
        "(allow network-inbound)",
        "(allow network-bind)",
    ] {
        assert!(!blocked.text.lines().any(|l| l == rule), "{rule}");
    }
    assert!(!blocked.text.contains("localhost"));
    assert!(!blocked.text.contains("com.apple.SecurityServer"));
    assert!(
        !blocked.text.contains("deny network-outbound"),
        "no socket can be reached anyway"
    );

    p.network = NetworkPolicy::Allowlist(vec!["example.com".into()]);
    let socket = fx.base.join("proxy.sock");
    let exe = fx.base.join("pled");
    let listed = build_profile(&p, Some(&bridge(&socket, &exe)), None);
    assert!(!listed.text.lines().any(|l| l == "(allow network-outbound)"));
    for rule in [
        "(allow network-bind (local ip \"localhost:41234\"))",
        "(allow network-inbound (local ip \"localhost:41234\"))",
        "(allow network-outbound (remote ip \"localhost:41234\"))",
    ] {
        assert!(listed.text.contains(rule), "{rule}");
    }
    assert!(
        rules_for(&listed, &socket)
            .iter()
            .any(|r| r.starts_with("(allow network-outbound (remote unix-socket"))
    );
    assert!(!rules_for(&listed, &exe).is_empty());

    // Without a bridge nothing opens (the caller refuses earlier).
    let none = build_profile(&p, None, None);
    assert!(!none.text.contains("localhost"));
    assert!(!none.text.lines().any(|l| l == "(allow network-outbound)"));
}

#[test]
fn session_cli_connects_only_to_the_literal_daemon_socket_with_or_without_a_proxy() {
    let fx = Fixture::new();
    let socket = fx.outside.join("custom.sock");
    let neighbor = fx.outside.join("other.sock");
    let proxy = fx.base.join("proxy.sock");
    let exe = fx.base.join("pled");
    let input = bridge(&proxy, &exe);
    let _listeners = [&socket, &neighbor, &proxy]
        .map(|path| std::os::unix::net::UnixListener::bind(path).unwrap());
    let mut p = policy(&fx, "strict");
    for path in [&socket, &neighbor] {
        p.read_only_roots.push(path.clone());
        p.denied_write.push(path.clone());
    }
    assert!(!allows_socket(&build_profile(&p, None, None), &socket));
    p.daemon_socket = Some(socket.clone());
    for listed in [false, true] {
        if listed {
            p.network = NetworkPolicy::Allowlist(vec!["example.com".into()]);
        }
        let profile = build_profile(&p, listed.then_some(&input), None);
        assert!(allows_socket(&profile, &socket));
        assert_eq!(allows_socket(&profile, &proxy), listed);
        assert!(!allows_socket(&profile, &neighbor));
        assert!(!profile.text.contains("(allow network-outbound)"));
        assert!(
            !profile
                .text
                .contains("(allow network-outbound (remote unix-socket (subpath")
        );
        assert!(
            !rules_for(&profile, &socket)
                .iter()
                .any(|rule| rule.starts_with("(allow file-read* (subpath"))
        );
        p.denied_read.push(fx.outside.clone());
        let denied = build_profile(&p, listed.then_some(&input), None);
        assert!(!allows_socket(&denied, &socket));
        p.denied_read.pop();
    }
}

#[cfg(unix)]
#[test]
fn strict_connects_only_to_declared_sockets_and_denies_still_win() {
    use std::os::unix::net::UnixListener;

    let fx = Fixture::new();
    let mut env = fx.env();
    env.os = crate::HostOs::Macos;
    let agent = fx.base.join("agent.sock");
    let docker = fx.home.join(".docker/run/docker.sock");
    let other = fx.base.join("other.sock");
    let late = fx.base.join("late.sock");
    let proxy = fx.base.join("proxy.sock");
    std::fs::create_dir_all(docker.parent().unwrap()).unwrap();
    let _listeners = [&agent, &docker, &other, &proxy].map(|p| UnixListener::bind(p).unwrap());
    std::fs::write(&late, "").unwrap();
    env.vars
        .insert("SSH_AUTH_SOCK".into(), agent.display().to_string());
    let lookup = |key: &str| env.vars.get(key).map(PathBuf::from);
    let mut cfg = config("strict");
    cfg.presets.ssh_agent = true;
    cfg.presets.docker = true;
    cfg.allow_read.push(other.display().to_string());
    cfg.allow_read.push(late.display().to_string());
    // An enclosing read root may subsume the individual preset socket.
    cfg.allow_read
        .push(fx.home.join(".docker").display().to_string());
    let mut p = fx
        .resolve_with(&cfg, &crate::ConsentStore::default(), &env)
        .policy;
    let replacement = fx.base.join("replacement.sock");
    let _replacement = UnixListener::bind(&replacement).unwrap();
    std::fs::rename(replacement, &late).unwrap();
    for listed in [false, true] {
        let exe = fx.base.join("pled");
        let input = bridge(&proxy, &exe);
        if listed {
            p.network = NetworkPolicy::Allowlist(vec!["example.com".into()]);
        }
        let profile =
            super::profile::build_profile_with_env(&p, listed.then_some(&input), None, lookup);
        for path in [&agent, &docker] {
            assert!(allows_socket(&profile, path), "{path:?}");
        }
        assert_eq!(allows_socket(&profile, &proxy), listed);
        assert!(!allows_socket(&profile, &other));
        assert!(!allows_socket(&profile, &late));
        assert!(
            !profile
                .text
                .contains("(allow network-outbound (remote unix-socket (subpath")
        );
        assert!(!profile.text.contains("(allow network-outbound)"));
    }
    cfg.presets.ssh_agent = false;
    cfg.deny_read.push(docker.display().to_string());
    let p = fx
        .resolve_with(&cfg, &crate::ConsentStore::default(), &env)
        .policy;
    let restricted = super::profile::build_profile_with_env(&p, None, None, lookup);
    assert!(!allows_socket(&restricted, &agent));
    assert!(!allows_socket(&restricted, &docker));
}

#[test]
fn paths_never_enter_the_profile_text() {
    let fx = Fixture::new();
    let mut p = policy(&fx, "default");
    let nasty = fx.base.join("a\") (allow file-write*) (\"b");
    std::fs::create_dir_all(&nasty).unwrap();
    p.writable_roots.push(nasty.clone());
    let profile = build_profile(&p, None, None);
    assert!(!profile.text.contains("a\\\")"));
    assert!(!profile.text.contains(&*nasty.to_string_lossy()));
    assert_eq!(keys(&profile, &nasty).len(), 1);
}

#[test]
fn a_symlinked_root_is_matched_by_its_target() {
    // `/tmp` -> `/private/tmp` and `/var` -> `/private/var` on macOS: the kernel
    // matches the resolved path, so the profile must name that one.
    let fx = Fixture::new();
    let link = fx.base.join("link");
    std::os::unix::fs::symlink(&fx.outside, &link).unwrap();
    let mut p = policy(&fx, "default");
    p.writable_roots.push(link.join("not-yet"));
    let profile = build_profile(&p, None, None);
    assert_eq!(keys(&profile, &fx.outside.join("not-yet")).len(), 1);
    assert!(keys(&profile, &link.join("not-yet")).is_empty());
}

#[test]
fn args_end_with_the_separator_and_carry_every_parameter() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let profile = build_profile(&p, None, None);
    let args: Vec<String> = profile
        .args()
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args[0], "-p");
    assert_eq!(args[1], profile.text);
    assert_eq!(args.last().unwrap(), "--");
    assert_eq!(args.len(), 3 + profile.params.len());
    let first: &(String, PathBuf) = &profile.params[0];
    assert_eq!(args[2], format!("-D{}={}", first.0, first.1.display()));
}

#[test]
fn the_system_temp_dir_is_writable_in_default_mode_only() {
    let fx = Fixture::new();
    let host_tmp = fx.base.join("var-folders-T");
    std::fs::create_dir_all(&host_tmp).unwrap();
    let default = build_profile(&policy(&fx, "default"), None, Some(&host_tmp));
    assert!(
        rules_for(&default, &host_tmp)
            .iter()
            .any(|r| r.starts_with("(allow file-write*")),
        "default"
    );
    let strict = build_profile(&policy(&fx, "strict"), None, Some(&host_tmp));
    assert!(keys(&strict, &host_tmp).is_empty(), "strict");
}
