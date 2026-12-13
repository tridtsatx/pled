//! A repository whose config names programs: reading it must not run them.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{commit_diff, file_diff, is_dirty, show_stat, worktree_statuses};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git binary required for pled-harness-vcs tests");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A script that records that it ran, and passes its input through.
fn tripwire(dir: &Path) -> (PathBuf, PathBuf) {
    let marker = dir.join("RAN");
    let script = dir.join("tripwire.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\ncat\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script, marker)
}

/// Two commits touching `a.txt`, then every config key that can run a program
/// pointed at the tripwire. Scripts live outside the worktree (`tmp/scripts`).
fn hostile_repo() -> (tempfile::TempDir, PathBuf, PathBuf, String) {
    let tmp = tempfile::tempdir().unwrap();
    let scripts = tmp.path().join("scripts");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    let (script, marker) = tripwire(&scripts);
    let script = script.display().to_string();
    git(&repo, &["init", "-q", "-b", "main", "."]);
    git(&repo, &["config", "user.email", "t@t"]);
    git(&repo, &["config", "user.name", "T"]);
    std::fs::write(repo.join(".gitattributes"), "*.txt diff=trip\n").unwrap();
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "one"]);
    std::fs::write(repo.join("a.txt"), "two\n").unwrap();
    git(&repo, &["commit", "-qam", "two"]);
    std::fs::write(repo.join("a.txt"), "three\n").unwrap();
    std::fs::create_dir_all(scripts.join("hooks")).unwrap();
    let hooks = scripts.join("hooks").display().to_string();
    for (key, value) in [
        ("core.fsmonitor", script.as_str()),
        ("core.hooksPath", hooks.as_str()),
        ("diff.external", script.as_str()),
        ("diff.trip.textconv", script.as_str()),
    ] {
        git(&repo, &["config", key, value]);
    }
    let head = String::from_utf8(
        Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&repo)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    (tmp, repo, marker, head)
}

#[test]
fn the_fixture_would_trip_an_unhardened_git() {
    let (_tmp, repo, marker, _) = hostile_repo();
    git(&repo, &["diff", "HEAD"]);
    assert!(
        marker.exists(),
        "the tripwire must be reachable by plain git"
    );
}

#[tokio::test]
async fn reading_a_repository_never_runs_its_configured_programs() {
    let (_tmp, repo, marker, head) = hostile_repo();
    assert!(is_dirty(&repo).await.unwrap());
    let touched = vec!["a.txt".to_string()];
    let statuses = worktree_statuses(&repo, &touched).await.unwrap();
    assert!(statuses.contains_key("a.txt"), "{statuses:?}");
    let diff = file_diff(&repo, "a.txt").await;
    assert!(diff.patch.is_some_and(|p| p.contains("+three")));
    let (patch, _) = commit_diff(&repo, &head).await.unwrap();
    assert!(patch.contains("+two"), "{patch}");
    assert!(show_stat(&repo, &head).await.unwrap().contains("a.txt"));
    assert!(
        !marker.exists(),
        "a program named by the repository's config ran"
    );
}
