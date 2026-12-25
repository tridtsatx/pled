use super::*;

#[test]
fn atomic_write_replaces_and_leaves_no_temp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("secret");
    write_private_atomic(&path, b"one").expect("first write");
    write_private_atomic(&path, b"two").expect("overwrite");
    assert_eq!(std::fs::read(&path).expect("read"), b"two");
    assert!(!path.with_extension("tmp").exists());
}

#[test]
fn atomic_write_into_missing_dir_fails_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("missing").join("secret");
    assert!(write_private_atomic(&path, b"x").is_err());
}

#[test]
fn create_new_refuses_an_existing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("f");
    private_open_options()
        .create_new(true)
        .open(&path)
        .expect("create");
    assert!(private_open_options().create_new(true).open(&path).is_err());
}

#[cfg(unix)]
mod unix_modes {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn created_dirs_are_0700_at_every_new_level() {
        let dir = tempfile::tempdir().expect("tempdir");
        let leaf = dir.path().join("a").join("b");
        create_private_dir(&leaf).expect("create");
        assert_eq!(mode(&leaf), 0o700);
        assert_eq!(mode(&dir.path().join("a")), 0o700);
    }

    #[test]
    fn existing_dir_keeps_its_mode_until_restricted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sub = dir.path().join("d");
        std::fs::create_dir(&sub).expect("mkdir");
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        create_private_dir(&sub).expect("create over existing");
        assert_eq!(mode(&sub), 0o755);
        restrict_dir(&sub).expect("restrict");
        assert_eq!(mode(&sub), 0o700);
    }

    #[test]
    fn files_are_0600_and_overwrite_keeps_old_bits_until_restricted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("f");
        drop(open_private(&path).expect("open"));
        assert_eq!(mode(&path), 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let file = open_private(&path).expect("reopen");
        assert_eq!(mode(&path), 0o644);
        restrict_file(&file).expect("restrict");
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn atomic_write_result_is_0600() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("secret");
        write_private_atomic(&path, b"x").expect("write");
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn open_private_and_atomic_write_do_not_follow_symlinks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim");
        std::fs::write(&victim, b"original").expect("victim");

        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&victim, &link).expect("symlink");
        assert!(open_private(&link).is_err());
        assert_eq!(std::fs::read(&victim).expect("read victim"), b"original");

        // Pre-planted `<path>.tmp` symlink must not be followed by atomic write.
        let target = dir.path().join("secret");
        let predictable_tmp = target.with_extension("tmp");
        std::os::unix::fs::symlink(&victim, &predictable_tmp).expect("tmp symlink");
        write_private_atomic(&target, b"new-secret").expect("atomic write");
        assert_eq!(std::fs::read(&target).expect("read target"), b"new-secret");
        assert_eq!(std::fs::read(&victim).expect("read victim"), b"original");
    }
}
