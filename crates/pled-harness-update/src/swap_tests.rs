//! Exercise the two-step Windows replacement on disposable files on every platform.

use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

use crate::install::{is_busy, old_path_n, swap_windows};

#[test]
fn a_held_backup_is_skipped_when_moving_the_running_exe_aside() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("pled.exe");
    std::fs::write(&exe, "running").unwrap();
    let held = old_path_n(&exe, 0);
    std::fs::create_dir(&held).unwrap();
    let new = tempfile::NamedTempFile::new_in(dir.path())
        .unwrap()
        .into_temp_path();
    std::fs::write(&new, "new").unwrap();
    swap_windows(new, &exe).unwrap();
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
    assert_eq!(
        std::fs::read_to_string(old_path_n(&exe, 1)).unwrap(),
        "running"
    );
    assert!(held.is_dir());
}

#[test]
fn a_failed_move_restores_the_original_exe() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("pled.exe");
    std::fs::write(&exe, "running").unwrap();
    let new = tempfile::NamedTempFile::new_in(dir.path())
        .unwrap()
        .into_temp_path();
    std::fs::rename(&new, dir.path().join("quarantined")).unwrap();
    assert!(swap_windows(new, &exe).is_err());
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "running");
    assert!(!old_path_n(&exe, 0).exists());
}

#[test]
fn a_busy_file_is_recognised_by_its_platform_codes() {
    assert!(is_busy(&Error::from(ErrorKind::ExecutableFileBusy)));
    // Windows sharing/lock codes are only busy on Windows.
    for code in [5, 32, 33] {
        let err = Error::from_raw_os_error(code);
        assert_eq!(is_busy(&err), cfg!(windows), "{code}");
    }
    assert!(!is_busy(&Error::from(ErrorKind::NotFound)));
}

#[test]
fn the_rename_aside_names_are_the_exe_plus_old_then_numbered() {
    let exe = Path::new(r"C:\Users\me\pled.exe");
    assert_eq!(
        old_path_n(exe, 0),
        PathBuf::from(r"C:\Users\me\pled.exe.old")
    );
    assert_eq!(
        old_path_n(exe, 2),
        PathBuf::from(r"C:\Users\me\pled.exe.old.2")
    );
}
