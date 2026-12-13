use pled_harness_sandbox::Access;

use super::*;
use crate::sandbox_fixture::Fixture;

fn denied_text(result: Result<PathBuf, ToolError>) -> String {
    match result {
        Err(ToolError::Denied(text)) => text,
        other => panic!("expected a denial, got {other:?}"),
    }
}

#[test]
fn a_secret_read_is_refused_with_the_rule_and_the_way_out() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    let text = denied_text(ctx.check_path(&fx.home.join(".ssh/id_rsa"), Access::Read));
    assert!(text.contains(".ssh"), "{text}");
    assert!(text.contains("protected as a secret"), "{text}");
    assert!(text.contains("sandbox.deny_read"), "{text}");
    assert!(text.contains("not by the user"), "{text}");
}

#[test]
fn relative_paths_resolve_against_the_working_directory_and_come_back_resolved() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    assert_eq!(
        ctx.check_path(Path::new("src/new.rs"), Access::Write)
            .unwrap(),
        fx.proj.join("src/new.rs")
    );
}

#[cfg(unix)]
#[test]
fn a_link_to_an_outside_file_can_be_read_but_not_written() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    let link = fx.proj.join("link.txt");
    std::os::unix::fs::symlink(fx.outside.join("data.txt"), &link).unwrap();
    assert_eq!(
        ctx.check_path(Path::new("link.txt"), Access::Read).unwrap(),
        fx.outside.join("data.txt"),
        "reads follow the link: default mode reads everywhere"
    );
    let text = denied_text(ctx.check_path(Path::new("link.txt"), Access::Write));
    assert!(text.contains("sandbox.allow_write"), "{text}");
}

#[test]
fn off_mode_and_a_missing_policy_check_nothing() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("off");
    let secret = fx.home.join(".ssh/id_rsa");
    assert_eq!(ctx.check_path(&secret, Access::Write).unwrap(), secret);
    assert_eq!(ctx.check_remove(&secret).unwrap(), secret);
    assert!(
        ctx.path_gate()
            .walk_filter(&fx.proj)
            .allows(Path::new("private"))
    );

    let bare = crate::test_support::stub_ctx(std::sync::Arc::new(
        crate::test_support::StubToolHost::default(),
    ));
    assert_eq!(bare.check_path(&secret, Access::Write).unwrap(), secret);
}

#[cfg(unix)]
#[test]
fn a_remove_judges_the_entry_not_the_link_target() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    let link = fx.proj.join("keys");
    std::os::unix::fs::symlink(fx.home.join(".ssh"), &link).unwrap();
    assert_eq!(ctx.check_remove(Path::new("keys")).unwrap(), link);
    assert!(ctx.check_remove(&fx.outside.join("data.txt")).is_err());
}

#[test]
fn the_walk_filter_hides_only_denied_subtrees_inside_the_root() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    let gate = ctx.path_gate();
    let filter = gate.walk_filter(&fx.proj);
    assert!(!filter.allows(Path::new("private")));
    assert!(!filter.allows(Path::new("private/x.txt")));
    assert!(filter.allows(Path::new("pub.txt")));
    assert!(filter.allows(Path::new("privately.txt")), "component-wise");
    assert!(
        gate.walk_filter(&fx.proj.join("src"))
            .allows(Path::new("lib.rs")),
        "a root with no rule inside filters nothing"
    );
    // The home directory is listable; its secret subtree is not.
    let home = gate.walk_filter(&fx.home);
    assert!(!home.allows(Path::new(".ssh/id_rsa")));
    assert!(home.allows(Path::new("notes.txt")));
}
