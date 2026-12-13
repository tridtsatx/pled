#[cfg(unix)]
use std::os::unix::fs::symlink;

use pled_harness_types::SandboxNetwork;

use super::*;
use crate::testkit::{Fixture, config};

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn off_mode_confines_nothing_and_ignores_the_project_file() {
    let fx = Fixture::new();
    fx.write_project_file("allow_write = [\"/\"]\n");
    let out = fx.resolve(&config("off"));
    assert!(!out.policy.is_enforced());
    assert_eq!(out.policy.network, NetworkPolicy::Full);
    assert!(out.pending_consent.is_none());
    assert!(out.warnings.is_empty());
    assert_eq!(out.policy.project_root, fx.proj);
}

#[test]
fn default_mode_policy() {
    let fx = Fixture::new();
    let out = fx.resolve(&config("default"));
    let p = &out.policy;
    assert_eq!(p.read_scope, ReadScope::Everywhere);
    assert!(p.read_only_roots.is_empty());
    assert_eq!(p.network, NetworkPolicy::Full);
    assert_eq!(p.project_root, fx.proj);
    assert_eq!(p.tmp_dir, fx.tmp);
    assert!(p.writable_roots.contains(&fx.proj));
    assert!(p.writable_roots.contains(&fx.tmp));
    assert!(p.writable_roots.contains(&fx.home.join(".cargo/registry")));
    assert!(
        p.writable_roots.contains(&fx.home.join(".npm")),
        "not created yet, still listed"
    );
    assert!(
        !p.writable_roots.contains(&fx.home),
        "home itself is not writable"
    );
    assert!(p.denied_read.contains(&fx.home.join(".ssh")));
    assert!(p.denied_read.contains(&fx.home.join(".docker/config.json")));
    assert_eq!(p.case_insensitive_paths, cfg!(windows));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn strict_mode_policy_hides_home_and_keeps_the_enabled_presets() {
    let fx = Fixture::new();
    let out = fx.resolve(&config("strict"));
    let p = &out.policy;
    assert_eq!(p.read_scope, ReadScope::Listed);
    assert_eq!(p.network, NetworkPolicy::Blocked);
    #[cfg(unix)]
    assert!(
        p.read_only_roots
            .iter()
            .any(|r| r == Path::new("/usr") || r.starts_with("/usr"))
    );
    assert!(p.read_only_roots.iter().all(|r| !r.starts_with(&fx.home)));
    assert!(
        !p.read_only_roots.contains(&PathBuf::from("/etc")),
        "only a subset of /etc"
    );
    assert_eq!(
        p.writable_roots[..2],
        [fx.proj.clone(), fx.tmp.clone()],
        "project and tmp first, then the presets' caches"
    );
    assert!(p.writable_roots.contains(&fx.home.join(".cargo/registry")));
    assert!(!p.writable_roots.contains(&fx.home));
    assert!(p.os_sandbox_required());
}

#[test]
fn strict_allowlist_is_normalized_deduplicated_and_never_empty() {
    let fx = Fixture::new();
    let mut cfg = config("strict");
    cfg.network = SandboxNetwork::Allowlist;
    cfg.network_allow = strs(&["Crates.IO", "crates.io", "*.GitHub.com", "bad host", "*"]);
    let out = fx.resolve(&cfg);
    assert_eq!(
        out.policy.network,
        NetworkPolicy::Allowlist(strs(&["crates.io", "*.github.com"]))
    );
    assert_eq!(out.warnings.len(), 2, "{:?}", out.warnings);

    cfg.network_allow.clear();
    assert_eq!(fx.resolve(&cfg).policy.network, NetworkPolicy::Blocked);
}

#[test]
fn network_settings_only_matter_in_strict_mode() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.network = SandboxNetwork::Allowlist;
    cfg.network_allow = strs(&["crates.io"]);
    assert_eq!(fx.resolve(&cfg).policy.network, NetworkPolicy::Full);
}

#[test]
fn allow_write_covers_nested_read_and_write_grants() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.allow_write = strs(&["~/work", "$HOME/work/new-dir"]);
    cfg.allow_read = strs(&["~/work"]);
    let out = fx.resolve(&cfg);
    assert!(out.policy.writable_roots.contains(&fx.home.join("work")));
    assert!(out.policy.read_only_roots.is_empty());
    assert!(
        !out.policy
            .writable_roots
            .contains(&fx.home.join("work/new-dir")),
        "covered by ~/work"
    );

    cfg.mode = SandboxMode::Strict;
    cfg.allow_write.clear();
    let strict = fx.resolve(&cfg);
    assert!(
        strict
            .policy
            .read_only_roots
            .contains(&fx.home.join("work"))
    );
}

#[test]
fn a_read_root_inside_a_writable_root_is_dropped() {
    let fx = Fixture::new();
    let mut cfg = config("strict");
    cfg.allow_write = strs(&["~/work"]);
    cfg.allow_read = strs(&["~/work/sub", "~/.cargo"]);
    let p = fx.resolve(&cfg).policy;
    assert!(!p.read_only_roots.contains(&fx.home.join("work/sub")));
    assert!(p.read_only_roots.contains(&fx.home.join(".cargo")));
}

#[test]
fn bad_config_entries_are_dropped_with_a_warning_each() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.allow_write = strs(&[
        "relative/dir",
        "~bob/x",
        "$UNSET_VAR/x",
        #[cfg(unix)]
        "~/work/missing/../x",
        "~/work",
    ]);
    let out = fx.resolve(&cfg);
    assert!(out.policy.writable_roots.contains(&fx.home.join("work")));
    let bad: Vec<_> = out
        .warnings
        .iter()
        .filter_map(|w| match w {
            ResolveWarning::BadEntry {
                list: "allow_write",
                entry,
                ..
            } => Some(entry.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        bad,
        [
            "relative/dir",
            "~bob/x",
            "$UNSET_VAR/x",
            #[cfg(unix)]
            "~/work/missing/../x"
        ]
    );
}

#[test]
fn too_many_entries_are_capped_with_one_warning() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.allow_write = (0..300).map(|n| format!("~/w{n}")).collect();
    let out = fx.resolve(&cfg);
    let capped = out
        .warnings
        .iter()
        .filter(|w| {
            matches!(
                w,
                ResolveWarning::TooManyEntries {
                    list: "allow_write",
                    ..
                }
            )
        })
        .count();
    assert_eq!(capped, 1);
    assert!(out.policy.writable_roots.contains(&fx.home.join("w255")));
    assert!(!out.policy.writable_roots.contains(&fx.home.join("w256")));
}

#[cfg(unix)]
#[test]
fn project_root_is_canonicalized_through_symlinks() {
    let fx = Fixture::new();
    let link = fx.base.join("proj-link");
    symlink(&fx.proj, &link).unwrap();
    let cfg = config("default");
    let env = fx.env();
    let consent = ConsentStore::default();
    let out = resolve_policy(&ResolveRequest {
        config: &cfg,
        project_root: &link,
        consent: &consent,
        env: &env,
        tmp_dir: &fx.tmp,
    })
    .unwrap();
    assert_eq!(out.policy.project_root, fx.proj);
    assert!(out.policy.writable_roots.contains(&fx.proj));
}

#[test]
fn a_missing_or_non_directory_project_root_is_an_error() {
    let fx = Fixture::new();
    let cfg = config("default");
    let env = fx.env();
    let consent = ConsentStore::default();
    let resolve = |root: &Path| {
        resolve_policy(&ResolveRequest {
            config: &cfg,
            project_root: root,
            consent: &consent,
            env: &env,
            tmp_dir: &fx.tmp,
        })
    };
    assert!(matches!(
        resolve(&fx.base.join("nope")),
        Err(ResolveError::ProjectRootNotDir(_))
    ));
    #[cfg(unix)]
    assert!(matches!(
        resolve(&fx.base.join("nope/../x")),
        Err(ResolveError::ProjectRoot { .. })
    ));
    assert!(matches!(
        resolve(&fx.outside.join("data.txt")),
        Err(ResolveError::ProjectRootNotDir(_))
    ));
}

#[test]
fn project_inside_a_denied_dir_is_flagged() {
    let fx = Fixture::new();
    let inside = fx.home.join(".ssh/proj");
    std::fs::create_dir_all(&inside).unwrap();
    let cfg = config("default");
    let env = fx.env();
    let consent = ConsentStore::default();
    let out = resolve_policy(&ResolveRequest {
        config: &cfg,
        project_root: &inside,
        consent: &consent,
        env: &env,
        tmp_dir: &fx.tmp,
    })
    .unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|w| matches!(w, ResolveWarning::ProjectRootDenied { .. }))
    );
}

#[test]
fn own_files_are_protected_but_spool_dirs_stay_readable_in_strict() {
    let fx = Fixture::new();
    let auth = fx.home.join(".local/state/pled/auth.json");
    let config_file = fx.home.join(".config/pled/config.toml");
    let spool = fx.home.join(".local/state/pled/tool-output");
    std::fs::create_dir_all(&spool).unwrap();
    let mut env = fx.env();
    env.own_secret_files = vec![auth.clone()];
    env.own_protected_files = vec![config_file.clone()];
    env.own_read_dirs = vec![spool.clone()];

    let default = fx
        .resolve_with(&config("default"), &ConsentStore::default(), &env)
        .policy;
    assert!(default.denied_read.contains(&auth));
    assert!(default.denied_write.contains(&config_file));
    assert!(
        !default.denied_read.contains(&config_file),
        "config.toml stays readable"
    );
    assert!(!default.denied_read.iter().any(|d| spool.starts_with(d)));

    let strict = fx
        .resolve_with(&config("strict"), &ConsentStore::default(), &env)
        .policy;
    assert!(strict.read_only_roots.contains(&spool));
}

#[test]
fn the_project_file_and_git_config_and_hooks_are_always_read_only() {
    let fx = Fixture::new();
    for mode in ["default", "strict"] {
        let p = fx.resolve(&config(mode)).policy;
        assert!(p.denied_write.contains(&fx.proj.join(".pled/sandbox.toml")));
        assert!(p.denied_write.contains(&fx.proj.join(".git/hooks")));
        assert!(p.denied_write.contains(&fx.proj.join(".git/config")));
        assert!(
            p.denied_write
                .contains(&fx.proj.join(".git/config.worktree"))
        );
    }
}

#[test]
fn macos_env_uses_case_folding_and_its_own_secret_list() {
    let fx = Fixture::new();
    let mut env = fx.env();
    env.os = HostOs::Macos;
    let p = fx
        .resolve_with(&config("default"), &ConsentStore::default(), &env)
        .policy;
    assert!(p.case_insensitive_paths);
    assert!(p.denied_read.contains(&fx.home.join("Library/Keychains")));
}

#[test]
fn windows_protects_profile_and_redirected_credentials_without_hiding_normal_files() {
    use crate::{Access, DenyReason, check_path};

    let fx = Fixture::new();
    let mut env = fx.env();
    env.os = HostOs::Windows;
    env.vars.remove("HOME");
    let roaming = fx.base.join("redirected");
    let local = fx.base.join("local");
    for (key, path) in [("APPDATA", &roaming), ("LOCALAPPDATA", &local)] {
        env.vars.insert(key.into(), path.display().to_string());
    }
    for mode in ["default", "strict"] {
        let mut cfg = config(mode);
        cfg.allow_write = vec![fx.base.display().to_string()];
        cfg.deny_read = vec!["$APPDATA/GH".into()];
        let out = fx.resolve_with(&cfg, &ConsentStore::default(), &env);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        let policy = &out.policy;
        assert!(policy.case_insensitive_paths);
        for access in [Access::Read, Access::Write] {
            assert!(check_path(policy, &fx.proj.join("src/main.rs"), access).is_ok());
            assert!(check_path(policy, &local.join("Pled/state/tool-output/x"), access).is_ok());
            for secret in [
                fx.home.join(".SSH/key"),
                fx.home.join("_netrc"),
                roaming.join("gh/hosts.yml"),
                roaming.join("gcloud/credentials.db"),
                roaming.join("Microsoft/Protect/key"),
                local.join("microsoft/CREDENTIALS/key"),
                local.join("Google/Chrome/User Data/Default/Cookies"),
            ] {
                assert!(
                    matches!(
                        check_path(policy, &secret, access).unwrap_err().reason,
                        DenyReason::Secret { .. }
                    ),
                    "{}",
                    secret.display()
                );
            }
        }
    }
}

#[test]
fn windows_keeps_explicit_private_reads_for_the_restricted_token_in_default() {
    let fx = Fixture::new();
    let mut env = fx.env();
    env.os = HostOs::Windows;
    let mut cfg = config("default");
    cfg.allow_read = strs(&["~/work"]);
    let p = fx.resolve_with(&cfg, &ConsentStore::default(), &env).policy;
    assert_eq!(p.read_scope, ReadScope::Everywhere);
    assert!(p.read_only_roots.contains(&fx.home.join("work")));
}

#[test]
fn windows_presets_only_lift_their_own_native_credentials() {
    use crate::{Access, check_path};
    let fx = Fixture::new();
    let mut env = fx.env();
    env.os = HostOs::Windows;
    let gh = fx.home.join("AppData/Roaming/GitHub CLI/hosts.yml");
    let pnpm = fx.home.join("AppData/Local/pnpm/config/auth.ini");
    let mut cfg = config("default");
    let consent = ConsentStore::default();
    let before = fx.resolve_with(&cfg, &consent, &env).policy;
    assert!(check_path(&before, &gh, Access::Read).is_err());
    assert!(check_path(&before, &pnpm, Access::Read).is_err());
    cfg.presets.github_cli = true;
    let after = fx.resolve_with(&cfg, &consent, &env).policy;
    assert!(check_path(&after, &gh, Access::Write).is_ok());
    assert!(check_path(&after, &pnpm, Access::Read).is_err());
    cfg.presets.npm_auth = true;
    let after = fx.resolve_with(&cfg, &consent, &env).policy;
    assert!(check_path(&after, &pnpm, Access::Read).is_ok());
    assert!(check_path(&after, &pnpm, Access::Write).is_err());
}

#[test]
fn windows_profile_wins_with_or_without_a_shell_home() {
    let fx = Fixture::new();
    for mut vars in [BTreeMap::new(), fx.env().vars] {
        vars.insert("USERPROFILE".into(), fx.outside.display().to_string());
        let (home, vars) = windows_env(vars, None, Some(fx.proj.clone()), None).unwrap();
        assert_eq!(home, fx.outside);
        assert_eq!(Path::new(&vars["HOME"]), fx.outside);
        assert_eq!(Path::new(&vars["APPDATA"]), fx.proj);
    }
    assert!(matches!(
        windows_env(BTreeMap::new(), None, None, None),
        Err(ResolveError::NoHome)
    ));
}

#[cfg(windows)]
#[test]
fn native_profile_and_known_folders_do_not_require_unix_home() {
    let env = ResolveEnv::from_process().unwrap();
    assert_eq!(env.os, HostOs::Windows);
    assert_eq!(env.home, dirs::home_dir().unwrap());
    assert!(Path::new(&env.vars["APPDATA"]).is_absolute());
    assert!(Path::new(&env.vars["LOCALAPPDATA"]).is_absolute());
    assert_eq!(env.vars["HOME"], env.home.to_string_lossy());
}

#[test]
fn nested_allowed_dirs_collapse_to_the_outer_one() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.allow_write = vec![fx.base.display().to_string()];
    let p = fx.resolve(&cfg).policy;
    assert_eq!(p.writable_roots, std::slice::from_ref(&fx.base));
}
