//! Own test binary: it changes the process environment, which no other test
//! may observe.

use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git binary required for pled-harness-vcs tests");
    assert!(out.status.success(), "git {args:?} failed");
}

#[tokio::test]
async fn an_inherited_repo_redirect_does_not_reach_the_query() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-b", "main", "."]);
    git(dir, &["config", "user.email", "t@t"]);
    git(dir, &["config", "user.name", "T"]);
    std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    git(dir, &["add", "a.txt"]);
    git(dir, &["commit", "-m", "root"]);
    std::fs::write(dir.join("a.txt"), "b\n").unwrap();

    let elsewhere = tempfile::tempdir().unwrap();
    // SAFETY: the only test of this binary, on a current-thread runtime; no
    // other thread reads the environment concurrently.
    unsafe {
        std::env::set_var("GIT_DIR", elsewhere.path());
        std::env::set_var("GIT_WORK_TREE", elsewhere.path());
        std::env::set_var("GIT_INDEX_FILE", elsewhere.path().join("index"));
    }
    assert_eq!(pled_harness_vcs::is_dirty(dir).await, Ok(true));
    let diff = pled_harness_vcs::file_diff(dir, "a.txt").await;
    assert_eq!(diff.status, Some(pled_harness_vcs::FileStatus::Modified));
    let patch = diff.patch.unwrap();
    assert!(patch.contains("-a"), "patch: {patch}");
    assert!(patch.contains("+b"), "patch: {patch}");
}
