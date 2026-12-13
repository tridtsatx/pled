use std::path::Path;
use std::process::Command;

use super::*;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git binary required for pled-harness-vcs tests");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test]
async fn tracked_changes_make_the_tree_dirty_untracked_files_do_not() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-b", "main", "."]);
    git(dir, &["config", "user.email", "t@t"]);
    git(dir, &["config", "user.name", "T"]);
    std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    git(dir, &["add", "a.txt"]);
    assert_eq!(is_dirty(dir).await, Ok(true), "staged on an unborn HEAD");
    git(dir, &["commit", "-m", "root"]);
    assert_eq!(is_dirty(dir).await, Ok(false));

    std::fs::write(dir.join("new.txt"), "n\n").unwrap();
    assert_eq!(is_dirty(dir).await, Ok(false), "untracked is not dirty");

    std::fs::write(dir.join("a.txt"), "b\n").unwrap();
    assert_eq!(is_dirty(dir).await, Ok(true));
    let sub = dir.join("sub");
    std::fs::create_dir(&sub).unwrap();
    assert_eq!(is_dirty(&sub).await, Ok(true), "from a subdirectory");
}

#[tokio::test]
async fn outside_a_repo_is_not_a_repo() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(is_dirty(tmp.path()).await, Err(VcsError::NotARepo));
}
