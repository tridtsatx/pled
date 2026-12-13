use pled_harness_types::Access;

use super::*;
use crate::check::check_path;
use crate::testkit::{Fixture, config};

fn message(fx: &Fixture, mode: &str, path: &Path, access: Access) -> String {
    let policy = fx.resolve(&config(mode)).policy;
    let denied = check_path(&policy, path, access).unwrap_err();
    explain_denial_with(&denied, Some(&fx.home), HostOs::Linux)
}

#[test]
fn a_denied_secret_names_the_rule_and_the_preset_that_lifts_it() {
    let fx = Fixture::new();
    let text = message(
        &fx,
        "default",
        &fx.home.join(".config/gh/hosts.yml"),
        Access::Read,
    );
    assert!(
        text.contains("hosts.yml") && text.contains("protected as a secret"),
        "{text}"
    );
    assert!(
        text.contains("GitHub CLI") && text.contains("sandbox.presets.github_cli"),
        "{text}"
    );
    assert!(text.contains("not by the user"), "{text}");
}

#[test]
fn a_plain_secret_points_at_deny_read_and_the_mode() {
    let fx = Fixture::new();
    let text = message(&fx, "default", &fx.home.join(".ssh/id_rsa"), Access::Read);
    assert!(
        text.contains("sandbox.deny_read") && text.contains("sandbox.mode"),
        "{text}"
    );
    assert!(!text.contains("preset"), "{text}");
}

#[test]
fn a_write_outside_the_roots_suggests_the_toolchain_preset_that_covers_it() {
    let fx = Fixture::new();
    let text = message(
        &fx,
        "default",
        &fx.home.join(".cargo/bin/tool"),
        Access::Write,
    );
    assert!(text.contains("sandbox.allow_write"), "{text}");
    assert!(
        !text.contains("preset"),
        "bin is read-only in the rust preset: {text}"
    );

    let mut cfg = config("default");
    cfg.presets.go = false;
    let policy = fx.resolve(&cfg).policy;
    let denied = check_path(&policy, &fx.home.join("go/pkg/mod/x"), Access::Write).unwrap_err();
    let text = explain_denial_with(&denied, Some(&fx.home), HostOs::Linux);
    assert!(
        text.contains("Go preset") && text.contains("sandbox.presets.go"),
        "{text}"
    );
}

#[test]
fn strict_mode_suggests_allow_read() {
    let fx = Fixture::new();
    let text = message(&fx, "strict", &fx.outside.join("data.txt"), Access::Read);
    assert!(
        text.contains("sandbox.allow_read") && text.contains("strict"),
        "{text}"
    );
}

#[test]
fn a_protected_file_says_to_edit_it_outside_the_agent() {
    let fx = Fixture::new();
    let text = message(&fx, "default", &fx.proj.join(".git/config"), Access::Write);
    assert!(
        text.contains("read-only") && text.contains("outside the agent"),
        "{text}"
    );
}

#[test]
fn without_a_home_only_setting_names_are_given() {
    let fx = Fixture::new();
    let policy = fx.resolve(&config("default")).policy;
    let denied = check_path(&policy, &fx.outside.join("x"), Access::Write).unwrap_err();
    let text = explain_denial_with(&denied, None, HostOs::Linux);
    assert!(
        text.contains("sandbox.allow_write") && !text.contains("preset"),
        "{text}"
    );
}
