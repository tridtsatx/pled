#[cfg(unix)]
use std::os::unix::fs::symlink;

use super::*;

fn canonical_tmp() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    (dir, root)
}

#[cfg(unix)]
#[test]
fn existing_path_is_canonicalized() {
    let (_guard, root) = canonical_tmp();
    std::fs::create_dir_all(root.join("a/b")).unwrap();
    symlink(root.join("a"), root.join("link")).unwrap();
    assert_eq!(
        resolve_path(&root.join("link/b")).unwrap(),
        root.join("a/b")
    );
}

#[cfg(unix)]
#[test]
fn parent_dir_after_a_symlink_follows_the_target_not_the_text() {
    let (_guard, root) = canonical_tmp();
    std::fs::create_dir_all(root.join("real/inner")).unwrap();
    std::fs::create_dir_all(root.join("proj")).unwrap();
    symlink(root.join("real/inner"), root.join("proj/link")).unwrap();
    // `proj/link/..` is `real`, not `proj`.
    assert_eq!(
        resolve_path(&root.join("proj/link/../new.txt")).unwrap(),
        root.join("real/new.txt")
    );
}

#[cfg(unix)]
#[test]
fn missing_tail_is_appended_to_the_canonical_prefix() {
    let (_guard, root) = canonical_tmp();
    std::fs::create_dir_all(root.join("a")).unwrap();
    symlink(root.join("a"), root.join("link")).unwrap();
    assert_eq!(
        resolve_path(&root.join("link/x/y.txt")).unwrap(),
        root.join("a/x/y.txt")
    );
}

#[cfg(unix)]
#[test]
fn parent_dir_in_the_missing_tail_is_refused() {
    let (_guard, root) = canonical_tmp();
    assert_eq!(
        resolve_path(&root.join("missing/../x")),
        Err(PathError::ParentInMissingTail)
    );
}

#[cfg(unix)]
#[test]
fn dangling_symlink_is_refused_even_as_the_last_component() {
    let (_guard, root) = canonical_tmp();
    symlink(root.join("nowhere"), root.join("dangling")).unwrap();
    assert!(matches!(
        resolve_path(&root.join("dangling")),
        Err(PathError::DanglingSymlink(_))
    ));
    assert!(matches!(
        resolve_path(&root.join("dangling/child")),
        Err(PathError::DanglingSymlink(_))
    ));
}

#[test]
fn a_file_used_as_a_directory_resolves_below_the_file() {
    let (_guard, root) = canonical_tmp();
    std::fs::write(root.join("file"), "x").unwrap();
    assert_eq!(
        resolve_path(&root.join("file/child")).unwrap(),
        root.join("file/child")
    );
}

#[test]
fn relative_paths_are_refused() {
    assert_eq!(resolve_path(Path::new("a/b")), Err(PathError::NotAbsolute));
}

#[cfg(windows)]
#[test]
fn drive_and_unc_roots_match_their_canonical_prefix_but_not_another_root() {
    for (root, inside, outside) in [
        (r"C:\Work", r"\\?\c:\WORK\new", r"D:\work\new"),
        (
            r"\\Host\Share\Дело",
            r"\\?\UNC\HOST\share\дело\x",
            r"\\host\other\дело\x",
        ),
    ] {
        let root = Path::new(root);
        assert!(is_within(Path::new(inside), root, true));
        assert!(!is_within(Path::new(outside), root, true));
        assert!(!is_within(&root.with_extension("other"), root, true));
    }
    assert_eq!(
        resolve_path(Path::new("C:relative")),
        Err(PathError::NotAbsolute)
    );
    assert!(matches!(
        resolve_path(Path::new(r"C:\work\auth.json::$DATA")),
        Err(PathError::Io { .. })
    ));
}

#[cfg(windows)]
#[test]
fn a_directory_junction_cannot_hide_a_secret_or_escape_the_project() {
    use crate::testkit::{Fixture, config};
    use crate::{Access, DenyReason, check_path};

    let fx = Fixture::new();
    let policy = fx.resolve(&config("default")).policy;
    let link = fx.proj.join("link");
    let plain = |path: &Path| pled_harness_types::strip_verbatim(path.display().to_string());
    let result = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(plain(&link))
        .arg(plain(&fx.home))
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(matches!(
        check_path(&policy, &link.join(".SSH/id_rsa"), Access::Read)
            .unwrap_err()
            .reason,
        DenyReason::Secret { .. }
    ));
    assert_eq!(
        check_path(&policy, &link.join("new"), Access::Write)
            .unwrap_err()
            .reason,
        DenyReason::OutsideWritableRoots
    );
}

#[test]
fn containment_is_component_wise() {
    let root = Path::new("/a/b");
    assert!(is_within(Path::new("/a/b"), root, false));
    assert!(is_within(Path::new("/a/b/c"), root, false));
    assert!(!is_within(Path::new("/a/bc"), root, false));
    assert!(!is_within(Path::new("/a"), root, false));
}

#[test]
fn case_folding_only_applies_when_asked() {
    let root = Path::new("/Users/me/Proj");
    assert!(!is_within(Path::new("/users/ME/proj/x"), root, false));
    assert!(is_within(Path::new("/users/ME/proj/x"), root, true));
    assert!(!is_within(Path::new("/users/me/projx"), root, true));
}
