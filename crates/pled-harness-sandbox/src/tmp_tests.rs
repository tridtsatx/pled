use super::*;

#[test]
fn session_ids_cannot_escape_the_base() {
    let base = Path::new("/cache/sandbox-tmp");
    assert_eq!(
        private_tmp_path(base, "abc-123_x"),
        Path::new("/cache/sandbox-tmp/abc-123_x")
    );
    assert_eq!(
        private_tmp_path(base, "../../etc"),
        Path::new("/cache/sandbox-tmp/______etc")
    );
    assert_eq!(
        private_tmp_path(base, "a/b"),
        Path::new("/cache/sandbox-tmp/a_b")
    );
    assert_eq!(
        private_tmp_path(base, ""),
        Path::new("/cache/sandbox-tmp/session")
    );
    let long = "x".repeat(500);
    let name = private_tmp_path(base, &long);
    assert_eq!(name.file_name().unwrap().len(), MAX_ID_CHARS);
}

#[test]
fn create_makes_private_dirs_and_is_idempotent() {
    let root = tempfile::tempdir().unwrap();
    let dir = private_tmp_path(&root.path().join("base"), "s1");
    create_private_tmp(&dir).unwrap();
    create_private_tmp(&dir).unwrap();
    for path in [dir.parent().unwrap(), dir.as_path()] {
        assert!(path.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", path.display());
        }
    }
}

#[test]
fn remove_deletes_the_tree_and_ignores_a_missing_dir() {
    let root = tempfile::tempdir().unwrap();
    let dir = private_tmp_path(root.path(), "s1");
    create_private_tmp(&dir).unwrap();
    std::fs::write(dir.join("f"), "x").unwrap();
    remove_private_tmp(&dir).unwrap();
    assert!(!dir.exists());
    remove_private_tmp(&dir).unwrap();
}
