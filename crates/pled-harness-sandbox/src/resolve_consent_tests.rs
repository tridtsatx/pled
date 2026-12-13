//! The project file's widening/narrowing split and the consent gate.

use pled_harness_types::SandboxNetwork;

use super::*;
use crate::check::check_path;
use crate::testkit::{Fixture, config};
use pled_harness_types::Access;

const WIDENING: &str = r#"
allow_write = ["../outside", "~/work"]
allow_read = ["../outside"]
network_allow = ["crates.io"]
"#;

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn widening_is_ignored_without_consent_and_reported_as_pending() {
    let fx = Fixture::new();
    fx.write_project_file(WIDENING);
    let out = fx.resolve(&config("default"));

    assert!(!out.policy.writable_roots.contains(&fx.outside));
    assert!(!out.policy.writable_roots.contains(&fx.home.join("work")));
    assert!(check_path(&out.policy, &fx.outside.join("x.txt"), Access::Write).is_err());

    let pending = out.pending_consent.expect("pending");
    assert_eq!(pending.project_root, fx.proj);
    assert_eq!(pending.file, fx.proj.join(".pled/sandbox.toml"));
    assert_eq!(
        pending.allow_write,
        [fx.outside.clone(), fx.home.join("work")]
    );
    assert_eq!(pending.allow_read, std::slice::from_ref(&fx.outside));
    assert_eq!(pending.network_allow, ["crates.io"]);
    assert_eq!(pending.sha256.len(), 64);
}

#[test]
fn widening_is_applied_once_approved() {
    let fx = Fixture::new();
    fx.write_project_file(WIDENING);
    let first = fx.resolve(&config("default"));
    let mut consent = ConsentStore::default();
    first.pending_consent.unwrap().approve_in(&mut consent);

    let out = fx.resolve_with(&config("default"), &consent, &fx.env());
    assert!(out.pending_consent.is_none());
    assert!(out.policy.writable_roots.contains(&fx.outside));
    assert!(out.policy.writable_roots.contains(&fx.home.join("work")));
    assert!(check_path(&out.policy, &fx.outside.join("x.txt"), Access::Write).is_ok());
}

#[test]
fn approved_read_and_network_additions_reach_the_strict_policy() {
    let fx = Fixture::new();
    fx.write_project_file("allow_read = [\"../outside\"]\nnetwork_allow = [\"Crates.io\"]\n");
    let mut cfg = config("strict");
    cfg.network = SandboxNetwork::Allowlist;
    cfg.network_allow = strs(&["static.crates.io", "crates.io"]);

    let before = fx.resolve(&cfg);
    assert!(!before.policy.read_only_roots.contains(&fx.outside));
    assert_eq!(
        before.policy.network,
        NetworkPolicy::Allowlist(strs(&["static.crates.io", "crates.io"]))
    );

    let mut consent = ConsentStore::default();
    before.pending_consent.unwrap().approve_in(&mut consent);
    let after = fx.resolve_with(&cfg, &consent, &fx.env()).policy;
    assert!(after.read_only_roots.contains(&fx.outside));
    assert_eq!(
        after.network,
        NetworkPolicy::Allowlist(strs(&["static.crates.io", "crates.io"])),
        "repeated host stays single"
    );
}

#[test]
fn editing_the_file_revokes_the_approval() {
    let fx = Fixture::new();
    fx.write_project_file(WIDENING);
    let mut consent = ConsentStore::default();
    fx.resolve(&config("default"))
        .pending_consent
        .unwrap()
        .approve_in(&mut consent);
    assert!(
        fx.resolve_with(&config("default"), &consent, &fx.env())
            .pending_consent
            .is_none()
    );

    // Same widening plus one more line: a different hash, no approval.
    fx.write_project_file(&format!("{WIDENING}\n# tweak\n"));
    let out = fx.resolve_with(&config("default"), &consent, &fx.env());
    assert!(out.pending_consent.is_some());
    assert!(!out.policy.writable_roots.contains(&fx.outside));
}

#[cfg(unix)]
#[test]
fn retargeting_a_grant_after_reload_requires_fresh_consent() {
    use std::os::unix::fs::symlink;

    let fx = Fixture::new();
    let cfg = config("strict");
    let env = fx.env();
    let link = fx.proj.join("shared");
    let a = &fx.outside;
    let b = fx.home.join("work");
    symlink(a, &link).unwrap();
    fx.write_project_file("allow_write = ['shared']");
    let first = fx.resolve(&cfg).pending_consent.unwrap();
    assert_eq!(first.allow_write, std::slice::from_ref(a));
    let path = fx.base.join("consent.toml");
    let mut store = ConsentStore::default();
    first.approve_in(&mut store);
    store.save(&path).unwrap();
    let mut store = ConsentStore::load(&path).unwrap();
    let approved = fx.resolve_with(&cfg, &store, &env);
    assert!(approved.consent_approved);
    assert!(check_path(&approved.policy, a, Access::Write).is_ok());

    let replacement = fx.proj.join("replacement");
    symlink(&b, &replacement).unwrap();
    std::fs::rename(replacement, link).unwrap();
    let changed = fx.resolve_with(&cfg, &store, &env);
    assert!(!changed.consent_approved);
    assert!(check_path(&changed.policy, &b, Access::Write).is_err());
    let pending = changed.pending_consent.unwrap();
    assert_eq!(pending.allow_write, std::slice::from_ref(&b));
    assert_ne!(pending.sha256, first.sha256);
    assert_eq!(pending.to_request().unwrap().sha256, pending.sha256);
    pending.approve_in(&mut store);
    let renewed = fx.resolve_with(&cfg, &store, &env);
    assert!(renewed.consent_approved && renewed.pending_consent.is_none());
    assert!(check_path(&renewed.policy, &b, Access::Write).is_ok());
    assert!(check_path(&renewed.policy, a, Access::Write).is_err());
}

#[test]
fn a_legacy_file_hash_prompts_once_then_is_replaced() {
    let fx = Fixture::new();
    fx.write_project_file("allow_write = ['../outside']");
    let cfg = config("strict");
    let file = load_project_file(&fx.proj).unwrap().unwrap();
    let path = fx.base.join("consent.toml");
    let mut legacy = ConsentStore::default();
    legacy.approve(fx.proj.clone(), file.sha256);
    legacy.save(&path).unwrap();

    let mut store = ConsentStore::load(&path).unwrap();
    let before = fx.resolve_with(&cfg, &store, &fx.env());
    assert!(!before.consent_approved);
    assert!(check_path(&before.policy, &fx.outside, Access::Write).is_err());
    before.pending_consent.unwrap().approve_in(&mut store);
    store.save(&path).unwrap();
    let store = ConsentStore::load(&path).unwrap();
    assert_eq!(store.approvals().len(), 1);
    let after = fx.resolve_with(&cfg, &store, &fx.env());
    assert!(after.consent_approved && after.pending_consent.is_none());
    assert!(check_path(&after.policy, &fx.outside, Access::Write).is_ok());
}

#[test]
fn approval_does_not_carry_to_another_project_with_the_same_file() {
    let fx = Fixture::new();
    fx.write_project_file(WIDENING);
    let mut consent = ConsentStore::default();
    fx.resolve(&config("default"))
        .pending_consent
        .unwrap()
        .approve_in(&mut consent);

    let twin = fx.base.join("twin");
    std::fs::create_dir_all(twin.join(".pled")).unwrap();
    std::fs::copy(
        fx.proj.join(".pled/sandbox.toml"),
        twin.join(".pled/sandbox.toml"),
    )
    .unwrap();
    let cfg = config("default");
    let env = fx.env();
    let out = resolve_policy(&ResolveRequest {
        config: &cfg,
        project_root: &twin,
        consent: &consent,
        env: &env,
        tmp_dir: &fx.tmp,
    })
    .unwrap();
    assert!(out.pending_consent.is_some());
    assert!(!out.policy.writable_roots.contains(&fx.outside));
}

#[test]
fn a_repository_cannot_open_the_home_directory_by_itself() {
    let fx = Fixture::new();
    fx.write_project_file("allow_write = [\"~\"]\nallow_read = [\"~\"]\n");
    for mode in ["default", "strict"] {
        let out = fx.resolve(&config(mode));
        assert!(!out.policy.writable_roots.contains(&fx.home), "{mode}");
        assert!(!out.policy.read_only_roots.contains(&fx.home), "{mode}");
        assert!(
            check_path(&out.policy, &fx.home.join("work/x"), Access::Write).is_err(),
            "{mode}"
        );
        assert_eq!(
            out.pending_consent.unwrap().allow_write,
            std::slice::from_ref(&fx.home)
        );
    }
}

#[test]
fn even_an_approved_home_grant_cannot_reopen_the_secrets() {
    let fx = Fixture::new();
    fx.write_project_file("allow_write = [\"~\"]\n");
    let mut consent = ConsentStore::default();
    fx.resolve(&config("default"))
        .pending_consent
        .unwrap()
        .approve_in(&mut consent);
    let policy = fx
        .resolve_with(&config("default"), &consent, &fx.env())
        .policy;
    assert!(policy.writable_roots.contains(&fx.home));
    assert!(check_path(&policy, &fx.home.join("work/new.txt"), Access::Write).is_ok());
    assert!(
        check_path(
            &policy,
            &fx.home.join(".ssh/authorized_keys"),
            Access::Write
        )
        .is_err()
    );
    assert!(check_path(&policy, &fx.home.join(".ssh/id_rsa"), Access::Read).is_err());
}

#[test]
fn narrowing_applies_without_consent() {
    let fx = Fixture::new();
    std::fs::create_dir_all(fx.proj.join("secrets")).unwrap();
    std::fs::create_dir_all(fx.proj.join("docs/generated")).unwrap();
    fx.write_project_file(
        "deny_read = [\"secrets\", \"../outside\"]\ndeny_write = [\"docs/generated\"]\n",
    );
    let out = fx.resolve(&config("default"));
    assert!(out.pending_consent.is_none(), "narrowing asks nothing");
    let p = &out.policy;
    assert!(p.denied_read.contains(&fx.proj.join("secrets")));
    assert!(p.denied_read.contains(&fx.outside));
    assert!(p.denied_write.contains(&fx.proj.join("docs/generated")));
    assert!(check_path(p, &fx.proj.join("secrets/key"), Access::Read).is_err());
    assert!(check_path(p, &fx.outside.join("data.txt"), Access::Read).is_err());
    assert!(check_path(p, &fx.proj.join("docs/generated/a.md"), Access::Read).is_ok());
    assert!(check_path(p, &fx.proj.join("docs/generated/a.md"), Access::Write).is_err());
}

#[test]
fn a_mixed_file_applies_its_narrowing_and_holds_back_its_widening() {
    let fx = Fixture::new();
    fx.write_project_file("deny_read = [\"secrets\"]\nallow_write = [\"../outside\"]\n");
    let out = fx.resolve(&config("default"));
    assert!(out.policy.denied_read.contains(&fx.proj.join("secrets")));
    assert!(!out.policy.writable_roots.contains(&fx.outside));
    assert!(out.pending_consent.is_some());
}

#[test]
fn project_deny_cannot_be_overridden_by_global_allow() {
    let fx = Fixture::new();
    fx.write_project_file("deny_read = [\"../outside\"]\n");
    let mut cfg = config("default");
    cfg.allow_write = vec![fx.outside.display().to_string()];
    let policy = fx.resolve(&cfg).policy;
    assert!(policy.writable_roots.contains(&fx.outside));
    assert!(check_path(&policy, &fx.outside.join("data.txt"), Access::Read).is_err());
    assert!(check_path(&policy, &fx.outside.join("data.txt"), Access::Write).is_err());
}

#[test]
fn project_entries_cannot_read_the_environment() {
    let fx = Fixture::new();
    fx.write_project_file("deny_read = [\"$HOME/x\"]\nallow_write = [\"$HOME\"]\n");
    let out = fx.resolve(&config("default"));
    let bad = out
        .warnings
        .iter()
        .filter(|w| {
            matches!(
                w,
                ResolveWarning::BadEntry {
                    origin: EntryOrigin::ProjectFile,
                    ..
                }
            )
        })
        .count();
    assert_eq!(bad, 2, "{:?}", out.warnings);
    assert!(out.pending_consent.is_none(), "nothing valid to approve");
}

#[test]
fn an_invalid_project_file_is_ignored_with_a_warning() {
    let fx = Fixture::new();
    fx.write_project_file("allow_write = [\"../outside\"]\nunknown_key = 1\n");
    let out = fx.resolve(&config("default"));
    assert!(out.pending_consent.is_none());
    assert!(!out.policy.writable_roots.contains(&fx.outside));
    assert!(
        out.warnings
            .iter()
            .any(|w| matches!(w, ResolveWarning::ProjectFileIgnored(_)))
    );
}

#[test]
fn a_sandboxed_command_cannot_rewrite_the_project_file_or_the_consent() {
    let fx = Fixture::new();
    let consent_file = fx.home.join(".local/state/pled/sandbox-consent.toml");
    let mut env = fx.env();
    env.own_protected_files = vec![consent_file.clone()];
    let mut cfg = config("default");
    // The project is the home directory: the worst case for self-approval.
    cfg.allow_write = vec![fx.home.display().to_string()];
    let policy = fx.resolve_with(&cfg, &ConsentStore::default(), &env).policy;
    assert!(check_path(&policy, &consent_file, Access::Write).is_err());
    assert!(check_path(&policy, &fx.proj.join(".pled/sandbox.toml"), Access::Write).is_err());
    assert!(check_path(&policy, &fx.proj.join(".pled/sandbox.toml"), Access::Read).is_ok());
}
