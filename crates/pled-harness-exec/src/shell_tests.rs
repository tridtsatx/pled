use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::choose;
#[cfg(unix)]
use super::runnable;

#[test]
fn only_a_runnable_posix_family_shell_is_taken_from_shell() {
    let bash = || Some(PathBuf::from("/opt/bin/bash"));
    let none = || None;
    // Everything exists except under /opt/missing.
    let exists = |shell: &Path| !shell.starts_with("/opt/missing");
    // (SHELL, bash on PATH?, expected)
    let table: &[(Option<&str>, bool, &str)] = &[
        (Some("/bin/bash"), true, "/bin/bash"),
        (Some("/usr/bin/zsh"), true, "/usr/bin/zsh"),
        (Some("/bin/sh"), true, "/bin/sh"),
        (Some("/usr/bin/dash"), true, "/usr/bin/dash"),
        (Some("/bin/ksh"), true, "/bin/ksh"),
        (Some("/bin/mksh"), true, "/bin/mksh"),
        (Some("zsh"), true, "zsh"),
        (Some("/usr/bin/fish"), true, "/opt/bin/bash"),
        (Some("/usr/bin/nu"), true, "/opt/bin/bash"),
        (Some("/usr/bin/xonsh"), true, "/opt/bin/bash"),
        // A basename match, not a substring one.
        (Some("/usr/bin/bash-fish"), true, "/opt/bin/bash"),
        // The right name, but nothing there to run.
        (Some("/opt/missing/bash"), true, "/opt/bin/bash"),
        (Some("/opt/missing/zsh"), false, "sh"),
        (Some("/usr/bin/fish"), false, "sh"),
        (Some(""), true, "/opt/bin/bash"),
        (None, true, "/opt/bin/bash"),
        (None, false, "sh"),
    ];
    for &(shell, has_bash, expected) in table {
        let chosen = if has_bash {
            choose(shell.map(OsStr::new), exists, bash)
        } else {
            choose(shell.map(OsStr::new), exists, none)
        };
        assert_eq!(
            chosen,
            PathBuf::from(expected),
            "SHELL={shell:?} bash={has_bash}"
        );
    }
}

#[cfg(unix)]
#[test]
fn runnable_means_an_executable_file_or_a_name_on_path() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let plain = tmp.path().join("bash");
    std::fs::write(&plain, "").unwrap();
    std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!runnable(&plain), "not executable");
    assert!(!runnable(tmp.path()), "a directory");
    assert!(!runnable(Path::new("/opt/missing/bash")));
    std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(runnable(&plain));
    assert!(runnable(Path::new("sh")), "sh is on PATH");
    assert!(!runnable(Path::new("pled-no-such-shell")));
}

#[test]
fn the_resolved_shell_is_posix_and_stable() {
    let first = super::task_shell();
    assert!(super::is_posix(first), "{first:?}");
    assert!(std::ptr::eq(first, super::task_shell()));
}

#[test]
fn android_prefers_real_bash_unless_forced_or_missing() {
    let termux_bash = PathBuf::from("/data/data/com.termux/files/usr/bin/bash");
    let exists = |p: &Path| p == termux_bash.as_path();

    // Termux $SHELL=bash wins when not forced.
    assert_eq!(
        super::choose_android_shell(false, true, Some(termux_bash.as_os_str()), exists, || None),
        Some(termux_bash.clone())
    );
    // Forced embedded overrides even when bash exists.
    assert_eq!(
        super::choose_android_shell(true, true, Some(termux_bash.as_os_str()), exists, || {
            Some(termux_bash.clone())
        }),
        None
    );
    // No bash (Shizuku /system/bin/sh is mksh) falls back to embedded worker.
    assert_eq!(
        super::choose_android_shell(
            false,
            true,
            Some(OsStr::new("/system/bin/sh")),
            |_| true,
            || None,
        ),
        None
    );
    // bash on PATH is used when $SHELL is not bash.
    assert_eq!(
        super::choose_android_shell(
            false,
            true,
            Some(OsStr::new("/system/bin/sh")),
            |_| true,
            || Some(termux_bash.clone()),
        ),
        Some(termux_bash)
    );
    // Without a registered worker, falls back to sh.
    assert_eq!(
        super::choose_android_shell(true, false, None, |_| false, || None),
        Some(PathBuf::from("sh"))
    );
}
