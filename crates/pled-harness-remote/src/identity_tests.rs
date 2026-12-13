use super::*;

#[test]
fn the_host_key_is_created_once_private_and_reloaded() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = remote_dir(tmp.path());
    let first = load_or_create(&dir).unwrap();
    let file = dir.join("host.key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
    }
    assert!(file.is_file());
    let second = load_or_create(&dir).unwrap();
    assert_eq!(first.public(), second.public());
}

#[test]
fn a_truncated_key_file_is_an_error_not_a_new_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = remote_dir(tmp.path());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("host.key"), [1u8; 5]).unwrap();
    assert!(matches!(
        load_or_create(&dir),
        Err(RemoteError::Store { .. })
    ));
}
