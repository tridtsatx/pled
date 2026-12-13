//! Presets, credential exceptions, linked worktrees and missing roots.

use super::*;
use crate::testkit::{Fixture, config};

fn denied(policy: &SandboxPolicy, path: &Path) -> bool {
    policy.denied_read.iter().any(|rule| path.starts_with(rule))
}

#[test]
fn tokens_are_denied_by_default_in_both_modes() {
    let fx = Fixture::new();
    for mode in ["default", "strict"] {
        let p = fx.resolve(&config(mode)).policy;
        for token in [
            ".npmrc",
            ".yarnrc",
            ".yarnrc.yml",
            ".config/gh/hosts.yml",
            ".config/pnpm/auth.ini",
        ] {
            assert!(denied(&p, &fx.home.join(token)), "{mode}: {token}");
        }
    }
}

#[test]
fn the_github_cli_preset_lifts_only_its_own_entry() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.presets.github_cli = true;
    let p = fx.resolve(&cfg).policy;
    assert!(!denied(&p, &fx.home.join(".config/gh/hosts.yml")));
    assert!(denied(&p, &fx.home.join(".npmrc")), "npm stays denied");
    assert!(denied(&p, &fx.home.join(".ssh/id_rsa")));
    assert!(p.writable_roots.contains(&fx.home.join(".config/gh")));
}

#[test]
fn the_npm_auth_preset_makes_the_token_files_readable_but_not_writable() {
    let fx = Fixture::new();
    let mut cfg = config("strict");
    cfg.presets.npm_auth = true;
    std::fs::write(fx.home.join(".npmrc"), "//registry:_authToken=x").unwrap();
    let p = fx.resolve(&cfg).policy;
    assert!(!denied(&p, &fx.home.join(".npmrc")));
    assert!(p.read_only_roots.contains(&fx.home.join(".npmrc")));
    assert!(
        !p.writable_roots
            .iter()
            .any(|root| fx.home.join(".npmrc").starts_with(root))
    );
}

#[test]
fn a_users_own_deny_survives_a_credential_preset() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.presets.github_cli = true;
    cfg.deny_read = vec!["~/.config/gh".to_owned()];
    assert!(denied(
        &fx.resolve(&cfg).policy,
        &fx.home.join(".config/gh/hosts.yml")
    ));
}

#[test]
fn toolchain_presets_follow_their_switch_in_both_modes() {
    let fx = Fixture::new();
    std::fs::create_dir_all(fx.home.join(".rustup")).unwrap();
    for mode in ["default", "strict"] {
        let mut cfg = config(mode);
        let p = fx.resolve(&cfg).policy;
        assert!(
            p.writable_roots.contains(&fx.home.join(".cargo/git")),
            "{mode}"
        );
        assert!(
            p.writable_roots.contains(&fx.home.join("go/pkg/mod")),
            "{mode}"
        );

        cfg.presets.rust = false;
        cfg.presets.go = false;
        let p = fx.resolve(&cfg).policy;
        assert!(
            !p.writable_roots.contains(&fx.home.join(".cargo/git")),
            "{mode}"
        );
        assert!(
            !p.writable_roots.contains(&fx.home.join("go/pkg/mod")),
            "{mode}"
        );
        assert!(p.writable_roots.contains(&fx.home.join(".npm")), "{mode}");
    }
}

#[test]
fn strict_shows_an_installed_toolchain_read_only_and_skips_a_missing_one() {
    let fx = Fixture::new();
    std::fs::create_dir_all(fx.home.join(".rustup")).unwrap();
    let p = fx.resolve(&config("strict")).policy;
    assert!(p.read_only_roots.contains(&fx.home.join(".rustup")));
    assert!(
        !p.read_only_roots.contains(&fx.home.join(".nvm")),
        "not installed"
    );
    let default = fx.resolve(&config("default")).policy;
    assert_eq!(
        default.read_only_roots.contains(&fx.home.join(".rustup")),
        cfg!(windows),
        "only a Windows token needs an explicit private toolchain read grant in default"
    );
}

#[test]
fn resolution_never_creates_a_root() {
    let fx = Fixture::new();
    let mut cfg = config("strict");
    cfg.allow_write = vec!["~/never/made".to_owned()];
    cfg.allow_read = vec!["~/also/missing".to_owned()];
    let before = std::fs::read_dir(&fx.home).unwrap().count();
    let p = fx.resolve(&cfg).policy;
    assert!(
        p.writable_roots.contains(&fx.home.join("never/made")),
        "kept, the runner skips it"
    );
    assert!(!fx.home.join("never").exists());
    assert!(!fx.home.join(".npm").exists());
    assert_eq!(std::fs::read_dir(&fx.home).unwrap().count(), before);
}

/// `fx.proj` becomes a linked worktree of a repository next to it.
fn link_worktree(fx: &Fixture) -> PathBuf {
    let common = fx.base.join("main/.git");
    let private = common.join("worktrees/proj");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(common.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(
        private.join("gitdir"),
        format!("{}\n", fx.proj.join(".git").display()),
    )
    .unwrap();
    std::fs::remove_dir_all(fx.proj.join(".git")).unwrap();
    std::fs::write(
        fx.proj.join(".git"),
        format!("gitdir: {}\n", private.display()),
    )
    .unwrap();
    common
}

#[test]
fn a_verified_linked_worktree_can_write_the_common_dir_but_not_its_config_or_hooks() {
    use pled_harness_types::Access;

    let fx = Fixture::new();
    let common = link_worktree(&fx);
    for mode in ["default", "strict"] {
        let out = fx.resolve(&config(mode));
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        let p = &out.policy;
        assert!(
            crate::check_path(p, &common.join("objects/ab/cdef"), Access::Write).is_ok(),
            "{mode}"
        );
        assert!(
            crate::check_path(p, &common.join("refs/heads/x"), Access::Write).is_ok(),
            "{mode}"
        );
        assert!(
            crate::check_path(p, &common.join("config"), Access::Write).is_err(),
            "{mode}"
        );
        assert!(
            crate::check_path(p, &common.join("hooks/pre-commit"), Access::Write).is_err(),
            "{mode}"
        );
        assert!(
            crate::check_path(p, &fx.proj.join(".git"), Access::Write).is_err(),
            "{mode}"
        );
        assert!(
            crate::check_path(p, &fx.base.join("main/src/lib.rs"), Access::Write).is_err(),
            "{mode}"
        );
    }
}

#[test]
fn a_forged_worktree_link_grants_nothing_and_warns() {
    use pled_harness_types::Access;

    let fx = Fixture::new();
    std::fs::remove_dir_all(fx.proj.join(".git")).unwrap();
    std::fs::write(
        fx.proj.join(".git"),
        format!("gitdir: {}\n", fx.home.join(".ssh").display()),
    )
    .unwrap();
    let out = fx.resolve(&config("default"));
    assert!(
        out.warnings
            .iter()
            .any(|w| matches!(w, ResolveWarning::WorktreeUnverified { .. }))
    );
    assert!(crate::check_path(&out.policy, &fx.home.join(".ssh/x"), Access::Write).is_err());
    assert!(!out.policy.writable_roots.contains(&fx.home.join(".ssh")));
}

#[cfg(unix)]
fn env_with_runtime(fx: &Fixture) -> (ResolveEnv, PathBuf) {
    let runtime = fx.base.join("run-user");
    std::fs::create_dir_all(&runtime).unwrap();
    let mut env = fx.env();
    env.vars
        .insert("XDG_RUNTIME_DIR".into(), runtime.display().to_string());
    (env, runtime)
}

#[cfg(unix)]
#[test]
fn engine_agent_and_bus_sockets_are_masked_but_the_daemon_socket_is_not() {
    let fx = Fixture::new();
    let (mut env, runtime) = env_with_runtime(&fx);
    let agent = fx.base.join("agent.sock");
    std::fs::write(&agent, "").unwrap();
    env.vars
        .insert("SSH_AUTH_SOCK".into(), agent.display().to_string());
    let daemon = runtime.join("pled/daemon.sock");
    std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
    std::fs::write(&daemon, "").unwrap();
    env.own_read_dirs = vec![daemon.clone()];

    for mode in ["default", "strict"] {
        let p = fx
            .resolve_with(&config(mode), &ConsentStore::default(), &env)
            .policy;
        for masked in [
            runtime.join("docker.sock"),
            runtime.join("podman/podman.sock"),
            runtime.join("bus"),
            runtime.join("gnupg/S.gpg-agent"),
            agent.clone(),
        ] {
            assert!(denied(&p, &masked), "{mode}: {}", masked.display());
        }
        assert!(!denied(&p, &daemon), "{mode}");
    }
    let strict = fx
        .resolve_with(&config("strict"), &ConsentStore::default(), &env)
        .policy;
    assert!(
        strict.read_only_roots.contains(&daemon),
        "strict shows the daemon socket"
    );
}

#[cfg(unix)]
#[test]
fn the_socket_presets_unmask_only_their_group_and_show_it_in_strict() {
    let fx = Fixture::new();
    let (mut env, runtime) = env_with_runtime(&fx);
    let agent = fx.base.join("agent.sock");
    let docker = runtime.join("docker.sock");
    std::fs::write(&agent, "").unwrap();
    std::fs::write(&docker, "").unwrap();
    env.vars
        .insert("SSH_AUTH_SOCK".into(), agent.display().to_string());

    let mut cfg = config("strict");
    cfg.presets.ssh_agent = true;
    let p = fx.resolve_with(&cfg, &ConsentStore::default(), &env).policy;
    assert!(!denied(&p, &agent));
    assert!(p.read_only_roots.contains(&agent));
    assert!(denied(&p, &docker), "docker stays masked");
    assert!(denied(&p, &runtime.join("bus")), "no preset lifts the bus");

    cfg.presets.ssh_agent = false;
    cfg.presets.docker = true;
    let p = fx.resolve_with(&cfg, &ConsentStore::default(), &env).policy;
    assert!(!denied(&p, &docker) && p.read_only_roots.contains(&docker));
    assert!(denied(&p, &agent));
}

#[cfg(unix)]
#[test]
fn without_a_runtime_dir_only_the_fixed_socket_paths_apply() {
    let fx = Fixture::new();
    let p = fx.resolve(&config("default")).policy;
    assert!(denied(&p, Path::new("/run/docker.sock")));
    assert!(denied(&p, &fx.home.join(".docker/run/docker.sock")));
    assert!(
        !p.denied_read
            .iter()
            .any(|r| r.ends_with("bus") && r != Path::new("/run/dbus/system_bus_socket"))
    );
}
