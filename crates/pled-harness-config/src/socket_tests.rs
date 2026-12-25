#![cfg(unix)]

use super::*;

#[test]
fn a_path_that_fits_is_kept() {
    let preferred = PathBuf::from("/run/user/1000/pled/daemon.sock");
    assert_eq!(
        fit_with(preferred.clone(), Path::new("/tmp/pled-1000"), 103),
        preferred
    );
}

#[test]
fn a_path_over_the_limit_moves_to_the_short_dir_stably() {
    let long = PathBuf::from(format!("/var/folders/{}/pled/daemon.sock", "x".repeat(120)));
    let short = Path::new("/tmp/pled-501");
    let fitted = fit_with(long.clone(), short, 103);
    assert_eq!(fitted.parent(), Some(short));
    assert!(fitted.as_os_str().len() <= 103);
    assert_eq!(fitted, fit_with(long.clone(), short, 103));
    let other = PathBuf::from(format!("/var/folders/{}/pled/daemon.sock", "y".repeat(120)));
    assert_ne!(fitted, fit_with(other, short, 103));
}

#[test]
fn the_boundary_is_inclusive() {
    let exact = PathBuf::from(format!("/{}", "a".repeat(102)));
    assert_eq!(exact.as_os_str().len(), 103);
    assert!(check_with(&exact, 103).is_ok());
    let over = PathBuf::from(format!("/{}", "a".repeat(103)));
    let err = check_with(&over, 103).expect_err("104 bytes does not fit");
    assert_eq!((err.len, err.max), (104, 103));
    assert!(err.to_string().contains("104 bytes"));
}

#[test]
fn the_real_fallback_always_fits() {
    let long = PathBuf::from(format!("/{}/daemon.sock", "z".repeat(300)));
    let fitted = fit_socket_path(long);
    assert!(check_socket_path(&fitted).is_ok());
    assert!(fitted.starts_with(short_private_dir()));
}

#[test]
fn short_private_dir_prefers_tmpdir_when_absolute_and_short_enough() {
    let termux_tmp = Some(std::ffi::OsString::from(
        "/data/data/com.termux/files/usr/tmp",
    ));
    assert_eq!(
        short_private_dir_from(termux_tmp, 10234, 107),
        PathBuf::from("/data/data/com.termux/files/usr/tmp/pled-10234")
    );
    let too_long = Some(std::ffi::OsString::from(format!("/{}", "t".repeat(100))));
    assert_eq!(
        short_private_dir_from(too_long, 10234, 107),
        PathBuf::from("/tmp/pled-10234")
    );
    assert_eq!(
        short_private_dir_from(Some(std::ffi::OsString::from("relative")), 7, 107),
        PathBuf::from("/tmp/pled-7")
    );
    assert_eq!(
        short_private_dir_from(None, 7, 107),
        PathBuf::from("/tmp/pled-7")
    );
}
