#[cfg(unix)]
use std::os::unix::fs::symlink;

use pled_harness_types::SandboxMode;

use super::*;
use crate::testkit::{Fixture, config};

fn policy(fx: &Fixture, mode: &str) -> SandboxPolicy {
    fx.resolve(&config(mode)).policy
}

fn reason(result: Result<PathBuf, Denied>) -> DenyReason {
    result.unwrap_err().reason
}

#[test]
fn project_is_readable_and_writable_including_the_root_itself() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    std::fs::write(fx.proj.join("a.txt"), "x").unwrap();
    for access in [Access::Read, Access::Write] {
        assert_eq!(
            check_path(&p, &fx.proj.join("a.txt"), access).unwrap(),
            fx.proj.join("a.txt")
        );
        assert_eq!(check_path(&p, &fx.proj, access).unwrap(), fx.proj);
    }
}

#[test]
fn relative_paths_are_taken_from_the_project_root() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    assert_eq!(
        check_path(&p, Path::new("src/new.rs"), Access::Write).unwrap(),
        fx.proj.join("src/new.rs")
    );
    assert_eq!(
        reason(check_path(&p, Path::new("../outside/x"), Access::Write)),
        DenyReason::OutsideWritableRoots
    );
}

#[test]
fn not_yet_existing_targets_are_judged_by_their_existing_ancestor() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let deep = fx.proj.join("a/b/c/new.txt");
    assert_eq!(check_path(&p, &deep, Access::Write).unwrap(), deep);
    assert_eq!(
        reason(check_path(
            &p,
            &fx.outside.join("a/b/new.txt"),
            Access::Write
        )),
        DenyReason::OutsideWritableRoots
    );
    assert_eq!(
        reason(check_path(&p, &fx.home.join("new.txt"), Access::Write)),
        DenyReason::OutsideWritableRoots
    );
}

#[test]
fn dot_dot_cannot_escape_the_project() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    for escape in [
        fx.proj.join("../outside/x"),
        fx.proj.join("sub/../../outside/x"),
        fx.proj.join(".pled/../../outside/x"),
    ] {
        std::fs::create_dir_all(fx.proj.join("sub")).unwrap();
        assert_eq!(
            reason(check_path(&p, &escape, Access::Write)),
            DenyReason::OutsideWritableRoots,
            "{}",
            escape.display()
        );
    }
    // `..` that stays inside is fine, and is folded by the OS, not by text.
    assert!(check_path(&p, &fx.proj.join(".pled/../ok.txt"), Access::Write).is_ok());
}

#[cfg(unix)]
#[test]
fn dot_dot_in_the_missing_tail_is_refused_not_folded() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let sneaky = fx.proj.join("missing/../../outside/x");
    assert!(matches!(
        reason(check_path(&p, &sneaky, Access::Write)),
        DenyReason::Unresolvable(_)
    ));
}

#[cfg(unix)]
#[test]
fn a_symlink_inside_the_project_does_not_launder_an_outside_target() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    symlink(&fx.outside, fx.proj.join("out")).unwrap();
    symlink(fx.outside.join("data.txt"), fx.proj.join("data-link")).unwrap();

    assert_eq!(
        reason(check_path(&p, &fx.proj.join("out/data.txt"), Access::Write)),
        DenyReason::OutsideWritableRoots
    );
    assert_eq!(
        reason(check_path(&p, &fx.proj.join("data-link"), Access::Write)),
        DenyReason::OutsideWritableRoots
    );
    // A missing file below the linked directory is still outside.
    assert_eq!(
        reason(check_path(&p, &fx.proj.join("out/new.txt"), Access::Write)),
        DenyReason::OutsideWritableRoots
    );
    // Reading outside is fine in default mode, and reports the real path.
    assert_eq!(
        check_path(&p, &fx.proj.join("data-link"), Access::Read).unwrap(),
        fx.outside.join("data.txt")
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_to_a_secret_is_a_secret_wherever_it_lives() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    symlink(fx.home.join(".ssh/id_rsa"), fx.proj.join("innocent.txt")).unwrap();
    symlink(fx.home.join(".ssh"), fx.proj.join("keys")).unwrap();
    for path in [fx.proj.join("innocent.txt"), fx.proj.join("keys/id_rsa")] {
        for access in [Access::Read, Access::Write] {
            assert!(
                matches!(
                    reason(check_path(&p, &path, access)),
                    DenyReason::Secret { .. }
                ),
                "{} {access:?}",
                path.display()
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn a_dangling_symlink_is_refused_as_a_write_target() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    symlink(fx.outside.join("not-yet"), fx.proj.join("dangling")).unwrap();
    assert!(matches!(
        reason(check_path(&p, &fx.proj.join("dangling"), Access::Write)),
        DenyReason::Unresolvable(_)
    ));
}

#[cfg(unix)]
#[test]
fn a_directory_symlink_inside_the_project_stays_usable() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    std::fs::create_dir_all(fx.proj.join("real")).unwrap();
    symlink(fx.proj.join("real"), fx.proj.join("alias")).unwrap();
    assert_eq!(
        check_path(&p, &fx.proj.join("alias/new.txt"), Access::Write).unwrap(),
        fx.proj.join("real/new.txt")
    );
}

#[test]
fn a_sibling_that_shares_a_name_prefix_is_not_inside() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let evil = fx.base.join("proj-evil");
    std::fs::create_dir_all(&evil).unwrap();
    assert_eq!(
        reason(check_path(&p, &evil.join("x"), Access::Write)),
        DenyReason::OutsideWritableRoots
    );
    assert_eq!(
        reason(check_path(&p, &fx.base.join("x"), Access::Write)),
        DenyReason::OutsideWritableRoots,
        "the project's parent"
    );
}

#[test]
fn default_mode_reads_everywhere_except_secrets_but_lists_their_parent() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    assert!(check_path(&p, &fx.outside.join("data.txt"), Access::Read).is_ok());
    assert!(
        check_path(&p, &fx.home, Access::Read).is_ok(),
        "listing ~ shows names"
    );
    #[cfg(unix)]
    assert!(check_path(&p, Path::new("/usr"), Access::Read).is_ok());
    for secret in [".ssh", ".ssh/id_rsa", ".ssh/not-yet/x"] {
        assert!(
            matches!(
                reason(check_path(&p, &fx.home.join(secret), Access::Read)),
                DenyReason::Secret { .. }
            ),
            "{secret}"
        );
    }
}

#[test]
fn deny_beats_allow() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.allow_write = vec![fx.home.join(".ssh").display().to_string()];
    cfg.allow_read = vec![fx.home.join(".ssh").display().to_string()];
    let p = fx.resolve(&cfg).policy;
    for access in [Access::Read, Access::Write] {
        assert!(matches!(
            reason(check_path(&p, &fx.home.join(".ssh/id_rsa"), access)),
            DenyReason::Secret { .. }
        ));
    }
    cfg.mode = SandboxMode::Strict;
    let strict = fx.resolve(&cfg).policy;
    assert!(matches!(
        reason(check_path(
            &strict,
            &fx.home.join(".ssh/id_rsa"),
            Access::Read
        )),
        DenyReason::Secret { .. }
    ));
}

#[test]
fn a_user_deny_inside_the_project_wins_over_the_project_being_writable() {
    let fx = Fixture::new();
    let mut cfg = config("default");
    cfg.deny_read = vec![fx.proj.join("private").display().to_string()];
    let p = fx.resolve(&cfg).policy;
    assert!(matches!(
        reason(check_path(
            &p,
            &fx.proj.join("private/notes"),
            Access::Write
        )),
        DenyReason::Secret { .. }
    ));
    assert!(check_path(&p, &fx.proj.join("public/notes"), Access::Write).is_ok());
}

#[test]
fn project_file_and_git_hooks_are_read_only_inside_the_writable_project() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let file = fx.proj.join(".pled/sandbox.toml");
    let hook = fx.proj.join(".git/hooks/pre-commit");
    for path in [&file, &hook] {
        assert!(matches!(
            reason(check_path(&p, path, Access::Write)),
            DenyReason::ReadOnly { .. }
        ));
        assert!(check_path(&p, path, Access::Read).is_ok());
    }
    assert!(check_path(&p, &fx.proj.join(".pled/memory.db"), Access::Write).is_ok());
    assert!(check_path(&p, &fx.proj.join(".git/index"), Access::Write).is_ok());
}

#[test]
fn removing_an_ancestor_of_a_protected_path_is_refused() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    for victim in [".pled", ".git", ".git/hooks", ".pled/sandbox.toml"] {
        assert!(check_remove(&p, &fx.proj.join(victim)).is_err(), "{victim}");
    }
    assert!(matches!(
        reason(check_remove(&p, &fx.proj)),
        DenyReason::ContainsProtected { .. }
    ));
    std::fs::create_dir_all(fx.proj.join("target/debug")).unwrap();
    assert_eq!(
        check_remove(&p, &fx.proj.join("target")).unwrap(),
        fx.proj.join("target")
    );
}

#[cfg(unix)]
#[test]
fn removing_a_symlink_judges_the_entry_not_its_target() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    symlink(fx.outside.join("data.txt"), fx.proj.join("link")).unwrap();
    symlink(fx.home.join(".ssh"), fx.proj.join("keys")).unwrap();
    assert_eq!(
        reason(check_path(&p, &fx.proj.join("link"), Access::Write)),
        DenyReason::OutsideWritableRoots,
        "writing through the link would hit the target"
    );
    assert_eq!(
        check_remove(&p, &fx.proj.join("link")).unwrap(),
        fx.proj.join("link")
    );
    assert!(
        check_remove(&p, &fx.proj.join("keys")).is_ok(),
        "unlinking the link keeps ~/.ssh intact"
    );
    assert!(check_remove(&p, &fx.outside.join("data.txt")).is_err());
}

#[test]
fn private_tmp_is_writable_and_other_tmp_is_not() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    assert!(check_path(&p, &fx.tmp.join("scratch/x"), Access::Write).is_ok());
    assert_eq!(
        reason(check_path(
            &p,
            &std::env::temp_dir().join("pled-sandbox-test-x"),
            Access::Write
        )),
        DenyReason::OutsideWritableRoots
    );
}

#[test]
fn toolchain_caches_are_writable_in_both_modes_and_only_with_their_preset() {
    let fx = Fixture::new();
    let cache = fx.home.join(".cargo/registry/index/x");
    for mode in ["default", "strict"] {
        assert!(
            check_path(&policy(&fx, mode), &cache, Access::Write).is_ok(),
            "{mode}"
        );
        assert_eq!(
            reason(check_path(
                &policy(&fx, mode),
                &fx.home.join(".cargo/bin/evil"),
                Access::Write
            )),
            DenyReason::OutsideWritableRoots,
            "bin is not a cache ({mode})"
        );
    }
    let mut cfg = config("default");
    cfg.presets.rust = false;
    let off = fx.resolve(&cfg).policy;
    assert!(check_path(&off, &cache, Access::Write).is_err());
}

#[test]
fn strict_mode_sees_only_the_listed_trees() {
    let fx = Fixture::new();
    let p = policy(&fx, "strict");
    assert!(check_path(&p, &fx.proj.join("a"), Access::Read).is_ok());
    assert!(check_path(&p, &fx.tmp, Access::Read).is_ok());
    #[cfg(unix)]
    assert!(check_path(&p, Path::new("/usr/pled-sandbox-probe"), Access::Read).is_ok());
    for hidden in [
        fx.home.join("work"),
        fx.home.clone(),
        fx.outside.join("data.txt"),
        #[cfg(unix)]
        PathBuf::from("/etc/shadow"),
        #[cfg(unix)]
        PathBuf::from("/etc"),
    ] {
        assert_eq!(
            reason(check_path(&p, &hidden, Access::Read)),
            DenyReason::OutsideVisibleRoots,
            "{}",
            hidden.display()
        );
    }
    #[cfg(unix)]
    assert_eq!(
        reason(check_path(
            &p,
            Path::new("/usr/pled-sandbox-probe"),
            Access::Write
        )),
        DenyReason::OutsideWritableRoots,
        "system dirs are read-only"
    );
}

#[cfg(unix)]
#[test]
fn strict_symlink_out_of_the_project_is_not_visible() {
    let fx = Fixture::new();
    let p = policy(&fx, "strict");
    symlink(fx.outside.join("data.txt"), fx.proj.join("link")).unwrap();
    assert_eq!(
        reason(check_path(&p, &fx.proj.join("link"), Access::Read)),
        DenyReason::OutsideVisibleRoots
    );
}

#[test]
fn case_folding_policies_catch_a_re_cased_protected_path() {
    let fx = Fixture::new();
    let mut p = policy(&fx, "default");
    let recased = fx.proj.join(".PLED/SANDBOX.TOML");
    if !p.case_insensitive_paths {
        assert!(check_path(&p, &recased, Access::Write).is_ok());
    }
    p.case_insensitive_paths = true;
    assert!(matches!(
        reason(check_path(&p, &recased, Access::Write)),
        DenyReason::ReadOnly { .. }
    ));
    assert!(matches!(
        reason(check_path(&p, &fx.home.join(".SSH/id_rsa"), Access::Read)),
        DenyReason::Secret { .. }
    ));
}

#[test]
fn off_mode_passes_everything_and_only_makes_paths_absolute() {
    let fx = Fixture::new();
    let p = policy(&fx, "off");
    assert_eq!(
        check_path(&p, &fx.home.join(".ssh/id_rsa"), Access::Write).unwrap(),
        fx.home.join(".ssh/id_rsa")
    );
    assert_eq!(
        check_path(&p, Path::new("rel/x"), Access::Read).unwrap(),
        fx.proj.join("rel/x")
    );
    assert!(check_remove(&p, &fx.proj).is_ok());
}

#[test]
fn denied_messages_name_the_operation_the_path_and_the_rule() {
    let fx = Fixture::new();
    let p = policy(&fx, "default");
    let err = check_path(&p, &fx.home.join(".ssh/id_rsa"), Access::Read).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("read"), "{text}");
    assert!(
        text.contains(&fx.home.join(".ssh/id_rsa").display().to_string()),
        "{text}"
    );
    assert!(text.contains("secret"), "{text}");
    assert_eq!(err.access, Access::Read);
}
