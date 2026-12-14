use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

/// Run a git command in the fixture repo; tests fail loudly if git is absent.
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

/// A committed worktree with tracked files for changed and clean cases.
struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    git(&dir, &["init", "-b", "main", "."]);
    git(&dir, &["config", "user.email", "t@t"]);
    git(&dir, &["config", "user.name", "T"]);
    std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    std::fs::write(dir.join("b.txt"), "b\n").unwrap();
    std::fs::write(dir.join("clean.txt"), "clean\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "root"]);
    Fixture { _tmp: tmp, dir }
}

#[test]
fn status_z_parses_xy_and_rename_pairs() {
    // `M ` staged-modified, ` M` worktree-modified, `??` untracked,
    // `R ` rename (new name first under -z, then the source record).
    let out = b"M  staged.rs\0 M dirty.rs\0?? loose.rs\0R  new.rs\0old.rs\0 D gone.rs\0";
    let map = parse_status_z(out);
    assert_eq!(map["staged.rs"], FileStatus::Modified);
    assert_eq!(map["dirty.rs"], FileStatus::Modified);
    assert_eq!(map["loose.rs"], FileStatus::New);
    assert_eq!(map["new.rs"], FileStatus::Renamed);
    assert_eq!(map["gone.rs"], FileStatus::Deleted);
    // The rename's source record is consumed, not keyed.
    assert!(!map.contains_key("old.rs"));
}

#[test]
fn status_z_gone_beats_renamed() {
    let map = parse_status_z(b"RD gone.rs\0old.rs\0");
    assert_eq!(map["gone.rs"], FileStatus::Deleted);
}

#[tokio::test]
async fn statuses_label_new_modified_deleted() {
    let fx = fixture();
    // a.txt: tracked, now modified. b.txt: tracked, deleted. u.txt: untracked.
    std::fs::write(fx.dir.join("a.txt"), "a changed\n").unwrap();
    std::fs::remove_file(fx.dir.join("b.txt")).unwrap();
    std::fs::write(fx.dir.join("u.txt"), "u\n").unwrap();
    let paths = vec![
        "a.txt".to_string(),
        "b.txt".to_string(),
        "u.txt".to_string(),
        "clean.txt".to_string(),     // clean tracked — no entry expected
        "../escape.txt".to_string(), // outside the worktree — skipped
    ];
    let root = worktree_root(&fx.dir).await.unwrap();
    let map = statuses_in(&fx.dir, &root, &paths).await.unwrap();
    assert_eq!(map["a.txt"], FileStatus::Modified);
    assert_eq!(map["b.txt"], FileStatus::Deleted);
    assert_eq!(map["u.txt"], FileStatus::New);
    assert!(!map.contains_key("clean.txt"));
    assert!(!map.contains_key("../escape.txt"));
}

#[tokio::test]
async fn statuses_from_a_subdir_key_on_the_input_spelling() {
    let fx = fixture();
    // Session cwd is a repo subdirectory: git reports root-relative paths,
    // the map still answers to the spellings it was asked about.
    let sub = fx.dir.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("s.txt"), "s\n").unwrap();
    std::fs::write(fx.dir.join("a.txt"), "a changed\n").unwrap();
    let abs = fx.dir.join("u2.rs");
    std::fs::write(&abs, "u2\n").unwrap();
    let paths = vec![
        "s.txt".to_string(),                // sub/u2.rs's sibling, untracked
        "../a.txt".to_string(),             // climbs back into the worktree
        abs.to_string_lossy().into_owned(), // absolute spelling
        "/etc/passwd".to_string(),          // outside — skipped
    ];
    let root = worktree_root(&sub).await.unwrap();
    let map = statuses_in(&sub, &root, &paths).await.unwrap();
    assert_eq!(map["s.txt"], FileStatus::New);
    assert_eq!(map["../a.txt"], FileStatus::Modified);
    assert_eq!(map[abs.to_string_lossy().as_ref()], FileStatus::New);
    assert!(!map.contains_key("/etc/passwd"));
}

/// An absolute spelling through a symlinked directory (macOS `/var` ->
/// `/private/var`) still lands in the worktree and keys on its own string.
#[cfg(unix)]
#[tokio::test]
async fn statuses_accept_an_absolute_spelling_through_a_symlink() {
    let fx = fixture();
    let link = tempfile::tempdir().unwrap();
    let alias = link.path().join("alias");
    std::os::unix::fs::symlink(&fx.dir, &alias).unwrap();
    std::fs::write(fx.dir.join("via.txt"), "v\n").unwrap();
    let spelled = alias.join("via.txt").to_string_lossy().into_owned();
    let root = worktree_root(&fx.dir).await.unwrap();
    let map = statuses_in(&fx.dir, &root, std::slice::from_ref(&spelled))
        .await
        .unwrap();
    assert_eq!(map[&spelled], FileStatus::New);
}

#[tokio::test]
async fn file_diff_modified_shows_worktree_patch() {
    let fx = fixture();
    // Replace the line — a pure append produces no `-` row to assert on.
    std::fs::write(fx.dir.join("a.txt"), "a changed\n").unwrap();
    let d = file_diff(&fx.dir, "a.txt").await;
    assert_eq!(d.status, Some(FileStatus::Modified));
    let patch = d.patch.unwrap();
    assert!(patch.contains("-a"));
    assert!(patch.contains("+a changed"));
    assert!(!d.truncated);
}

#[tokio::test]
async fn file_diff_from_a_subdir_diffs_against_head() {
    let fx = fixture();
    // cwd inside the repo but not at its root: the path is still tracked, so
    // the patch is the real worktree diff, not a synthetic add-all.
    let sub = fx.dir.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(fx.dir.join("a.txt"), "a changed\n").unwrap();
    let d = file_diff(&sub, "../a.txt").await;
    assert_eq!(d.status, Some(FileStatus::Modified));
    let patch = d.patch.unwrap();
    assert!(patch.contains("-a"), "patch: {patch}");
    assert!(patch.contains("+a changed"), "patch: {patch}");
}

#[tokio::test]
async fn file_diff_untracked_gets_add_all_patch() {
    let fx = fixture();
    std::fs::write(fx.dir.join("fresh.rs"), "fn main() {}\n").unwrap();
    let d = file_diff(&fx.dir, "fresh.rs").await;
    assert_eq!(d.status, Some(FileStatus::New));
    let patch = d.patch.unwrap();
    assert!(patch.contains("+fn main() {}"), "patch: {patch}");
}

#[tokio::test]
async fn file_diff_deleted_shows_removal() {
    let fx = fixture();
    std::fs::remove_file(fx.dir.join("a.txt")).unwrap();
    let d = file_diff(&fx.dir, "a.txt").await;
    assert_eq!(d.status, Some(FileStatus::Deleted));
    let patch = d.patch.unwrap();
    assert!(patch.contains("-a"), "patch: {patch}");
}

#[tokio::test]
async fn file_diff_clean_file_has_no_patch() {
    let fx = fixture();
    let d = file_diff(&fx.dir, "a.txt").await;
    assert_eq!(d.patch, None);
    assert_eq!(d.note, None);
}

/// A repo without commits: whatever this git version says about the unborn
/// HEAD, a new file still gets its add-all patch, not a git error note.
#[tokio::test]
async fn file_diff_unborn_head_patches_a_new_file() {
    let tmp = tempfile::tempdir().unwrap();
    git(tmp.path(), &["init", "-b", "main", "."]);
    std::fs::write(tmp.path().join("fresh.rs"), "fn main() {}\n").unwrap();
    let d = file_diff(tmp.path(), "fresh.rs").await;
    assert_eq!(d.note, None);
    let patch = d.patch.expect("add-all patch");
    assert!(patch.contains("+fn main() {}"), "patch: {patch}");
}

#[test]
fn unborn_head_messages_classify_as_empty_repo() {
    for stderr in [
        "fatal: bad revision 'HEAD'",
        "fatal: ambiguous argument 'HEAD': unknown revision or path not in the working tree.",
        "fatal: your current branch 'main' does not have any commits yet",
    ] {
        assert!(
            matches!(classify_failure(stderr), VcsError::EmptyRepo),
            "{stderr}"
        );
    }
}

#[tokio::test]
async fn file_diff_not_a_repo_still_patches_existing_file() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("x.rs"), "let x = 1;\n").unwrap();
    let d = file_diff(tmp.path(), "x.rs").await;
    // No repo: the --no-index fallback still produces the add-all patch.
    assert_eq!(d.status, None);
    assert!(d.patch.is_some(), "expected synthetic patch, got {d:?}");
}

/// The same file spelled natively and as git reports it (forward slashes,
/// possibly another case) is one path.
#[test]
fn git_reported_paths_key_like_native_ones() {
    let native = r"C:\Users\Me\proj\a.rs";
    let reported = r"C:/Users/me/proj/a.rs";
    // The Windows rules are pure text, so they are asserted on every OS.
    let key = pled_harness_types::paths::path_key;
    assert_eq!(key(native, true), key(reported, true));
    assert_eq!(key(native, true), key(native.to_lowercase().as_str(), true));
}
