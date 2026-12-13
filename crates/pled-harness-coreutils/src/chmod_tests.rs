use std::fs;

use super::{Change, apply, parse_mode, rwx};
use crate::platform::derived_mode;
use crate::test_util::run_in;

fn mode_of(text: &str, current: u32, is_dir: bool) -> u32 {
    let change = parse_mode(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    apply(&change, current, is_dir)
}

#[test]
fn octal_modes_replace_everything() {
    assert_eq!(mode_of("755", 0o644, false), 0o755);
    assert_eq!(mode_of("0600", 0o777, false), 0o600);
    assert_eq!(mode_of("4755", 0o644, false), 0o4755);
    assert!(matches!(parse_mode("644"), Ok(Change::Absolute(0o644))));
    for bad in ["", "8", "75555", "u", "u+q", "+x,", "u+x u", "x+u"] {
        assert!(parse_mode(bad).is_err(), "{bad}");
    }
}

#[test]
fn symbolic_who_and_operators() {
    assert_eq!(mode_of("u+x", 0o644, false), 0o744);
    assert_eq!(mode_of("go-r", 0o644, false), 0o600);
    assert_eq!(mode_of("a=r", 0o755, false), 0o444);
    assert_eq!(mode_of("a+rw", 0o000, false), 0o666);
    assert_eq!(mode_of("u=rwx,go=rx", 0o000, false), 0o755);
    assert_eq!(mode_of("g=u", 0o750, false), 0o770);
    assert_eq!(mode_of("o=g", 0o750, false), 0o755);
    assert_eq!(mode_of("u-w+x", 0o644, false), 0o544);
    assert_eq!(mode_of("a=", 0o644, false), 0o000);
    assert_eq!(mode_of("u+s", 0o755, false), 0o4755);
    assert_eq!(mode_of("g+s", 0o755, false), 0o2755);
    assert_eq!(mode_of("+t", 0o755, true), 0o1755);
}

#[test]
fn without_who_the_umask_limits_plus_and_equals() {
    assert_eq!(mode_of("+x", 0o644, false), 0o755);
    assert_eq!(mode_of("+w", 0o444, false), 0o644);
    assert_eq!(mode_of("=rw", 0o777, false), 0o644);
    assert_eq!(mode_of("-w", 0o666, false), 0o444);
    assert_eq!(mode_of("u+", 0o640, false), 0o640);
}

#[test]
fn capital_x_sets_execute_on_directories_and_executables_only() {
    assert_eq!(mode_of("a+X", 0o644, false), 0o644);
    assert_eq!(mode_of("a+X", 0o744, false), 0o755);
    assert_eq!(mode_of("a+X", 0o644, true), 0o755);
}

#[test]
fn rwx_text() {
    assert_eq!(rwx(0o755), "rwxr-xr-x");
    assert_eq!(rwx(0o000), "---------");
}

#[cfg(unix)]
fn unix_mode(dir: &tempfile::TempDir, name: &str) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(dir.path().join(name))
        .expect("meta")
        .permissions()
        .mode()
        & 0o7777
}

#[cfg(unix)]
#[test]
fn chmod_changes_files_and_reports() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("f"), "x").expect("write");
    let out = run_in(dir.path(), "chmod", &["600", "f"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(unix_mode(&dir, "f"), 0o600);
    let out = run_in(dir.path(), "chmod", &["-v", "u+x", "f"], None);
    assert_eq!(
        out.stdout_lossy(),
        "mode of 'f' changed from 0600 (rw-------) to 0700 (rwx------)\n"
    );
    let out = run_in(dir.path(), "chmod", &["-v", "u+x", "f"], None);
    assert_eq!(
        out.stdout_lossy(),
        "mode of 'f' retained as 0700 (rwx------)\n"
    );
    let out = run_in(dir.path(), "chmod", &["-c", "u+x", "f"], None);
    assert_eq!(out.stdout.len(), 0);
    // `-x` is a mode here, not an option
    let out = run_in(dir.path(), "chmod", &["-x", "f"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(unix_mode(&dir, "f"), 0o600);
}

#[cfg(unix)]
#[test]
fn chmod_recurses_and_skips_links() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("d/e")).expect("mkdir");
    fs::write(dir.path().join("d/e/f"), "x").expect("write");
    fs::write(dir.path().join("outside"), "x").expect("write");
    std::os::unix::fs::symlink("../outside", dir.path().join("d/link")).expect("link");
    let before = unix_mode(&dir, "outside");
    let out = run_in(dir.path(), "chmod", &["-R", "go-rwx", "d"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(unix_mode(&dir, "d/e/f") & 0o077, 0);
    assert_eq!(unix_mode(&dir, "d") & 0o077, 0);
    assert_eq!(unix_mode(&dir, "outside"), before);
}

#[test]
fn chmod_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run_in(dir.path(), "chmod", &["644", "missing"], None);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr
            .contains("cannot access 'missing': No such file or directory"),
        "{}",
        out.stderr
    );
    assert_eq!(
        run_in(dir.path(), "chmod", &["-f", "644", "missing"], None).stderr,
        ""
    );
    assert_eq!(run_in(dir.path(), "chmod", &[], None).code, 2);
    assert_eq!(run_in(dir.path(), "chmod", &["644"], None).code, 2);
    assert_eq!(run_in(dir.path(), "chmod", &["bogus", "f"], None).code, 2);
}

#[test]
fn chmod_readonly_roundtrip_on_every_os() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("f");
    fs::write(&path, "x").expect("write");
    assert_eq!(run_in(dir.path(), "chmod", &["a-w", "f"], None).code, 0);
    assert!(fs::metadata(&path).expect("meta").permissions().readonly());
    assert_eq!(run_in(dir.path(), "chmod", &["u+w", "f"], None).code, 0);
    assert!(!fs::metadata(&path).expect("meta").permissions().readonly());
}

/// The mode a file keeps on a file system with only the read-only attribute.
fn kept(text: &str, current: u32) -> u32 {
    derived_mode(false, mode_of(text, current, false) & 0o222 == 0)
}

#[test]
fn only_the_write_bits_matter_to_a_read_only_attribute() {
    // read-only: no write bit left
    for text in ["-w", "a-w", "u-w", "444", "400", "a=r", "u=r,go="] {
        assert_eq!(kept(text, 0o644), 0o444, "{text}");
    }
    // writable: some write bit stays or comes
    for text in [
        "+w", "u+w", "644", "755", "600", "go-w", "go-rwx", "+x", "u+s",
    ] {
        assert_eq!(kept(text, 0o644), 0o644, "{text}");
    }
    assert_eq!(kept("+w", 0o444), 0o644);
    assert_eq!(kept("u+w", 0o444), 0o644);
    assert_eq!(kept("+x", 0o444), 0o444);
    assert_eq!(kept("go+w", 0o444), 0o644);
    assert_eq!(derived_mode(true, false), 0o755);
    assert_eq!(derived_mode(true, true), 0o555);
}

#[cfg(windows)]
#[test]
fn chmod_on_ntfs_reports_what_the_attribute_keeps() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("f"), "x").expect("write");
    let say = |args: &[&str]| run_in(dir.path(), "chmod", args, None).stdout_lossy();
    assert_eq!(
        say(&["-v", "a-w", "f"]),
        "mode of 'f' changed from 0644 (rw-r--r--) to 0444 (r--r--r--)\n"
    );
    assert_eq!(
        say(&["-v", "a-w", "f"]),
        "mode of 'f' retained as 0444 (r--r--r--)\n"
    );
    assert_eq!(say(&["-c", "+x", "f"]), "");
    assert_eq!(
        say(&["-c", "u+w", "f"]),
        "mode of 'f' changed from 0444 (r--r--r--) to 0644 (rw-r--r--)\n"
    );
    // execute and group bits are accepted and keep the file as it is
    assert_eq!(
        say(&["-v", "755", "f"]),
        "mode of 'f' retained as 0644 (rw-r--r--)\n"
    );
}
