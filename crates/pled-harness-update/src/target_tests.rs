use std::path::Path;

use pled_harness_types::UpdateSource;

use super::target::{NotReplaceable, check};

#[test]
fn a_writable_private_dir_is_replaceable() {
    let dir = tempfile::tempdir().expect("dir");
    let exe = crate::testing::installed_exe(dir.path());
    let resolved = check(&exe).expect("replaceable");
    assert_eq!(resolved, exe.canonicalize().expect("canon"));
}

#[test]
fn package_manager_paths_are_left_alone() {
    for path in [
        "/usr/bin/pled",
        "/usr/lib/pled/pled",
        "/nix/store/x-pled/bin/pled",
    ] {
        assert!(
            matches!(
                check(Path::new(path)),
                Err(NotReplaceable::PackageManager(_))
            ),
            "{path}"
        );
    }
}

#[test]
fn package_hints_use_the_owner_instead_of_the_shell_installer() {
    assert_eq!(
        check(Path::new("/usr/bin/pled"))
            .unwrap_err()
            .update_source(),
        UpdateSource::PackageManager
    );
    assert_eq!(
        check(Path::new("/opt/homebrew/Cellar/pled/1/bin/pled"))
            .unwrap_err()
            .update_source(),
        UpdateSource::Managed("Homebrew".into())
    );
}

#[test]
fn a_binary_inside_an_app_bundle_is_left_alone_even_through_a_link() {
    // `~/.local/bin/pled` is a link into `Pled Harness.app`: the bundle is signed as a whole.
    let dir = tempfile::tempdir().expect("dir");
    let macos = dir.path().join("Pled Harness.app/Contents/MacOS");
    std::fs::create_dir_all(&macos).expect("bundle");
    let inside = crate::testing::installed_exe(&macos);
    assert!(matches!(check(&inside), Err(NotReplaceable::AppBundle(_))));
    let link = dir.path().join("pled");
    std::os::unix::fs::symlink(&inside, &link).expect("symlink");
    assert!(matches!(check(&link), Err(NotReplaceable::AppBundle(_))));
}

#[test]
fn a_symlink_into_a_package_path_is_a_package_path() {
    // The link is in a writable dir, its target is not ours to replace.
    let dir = tempfile::tempdir().expect("dir");
    let link = dir.path().join("pled");
    std::os::unix::fs::symlink("/usr/bin/env", &link).expect("symlink");
    assert!(matches!(
        check(&link),
        Err(NotReplaceable::PackageManager(_))
    ));
}

#[test]
fn a_deleted_exe_resolves_to_where_it_was() {
    let dir = tempfile::tempdir().expect("dir");
    let exe = crate::testing::installed_exe(dir.path());
    let deleted = format!("{} (deleted)", exe.display());
    assert_eq!(
        check(Path::new(&deleted)).expect("replaceable"),
        exe.canonicalize().expect("canon")
    );
}

#[test]
fn a_read_only_dir_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("dir");
    let exe = crate::testing::installed_exe(dir.path());
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).expect("chmod");
    let result = check(&exe);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).expect("restore");
    // Root ignores directory modes; there the dir is writable, so only assert for others.
    if !crate::testing::is_root() {
        assert!(matches!(result, Err(NotReplaceable::ReadOnlyDir(_))));
    }
}

#[test]
fn windows_package_manager_and_admin_installs_are_refused() {
    use super::target::windows_owner;
    for (path, owner) in [
        (
            r"C:\Program Files\WindowsApps\Pled_1.0_x64__abc\pled.exe",
            "Microsoft Store",
        ),
        (r"C:\Users\me\scoop\apps\pled\current\pled.exe", "scoop"),
        (r"C:\Users\me\scoop\shims\pled.exe", "scoop"),
        (
            r"C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\x\pled.exe",
            "winget",
        ),
        (
            r"C:\Users\me\AppData\Local\Microsoft\WinGet\Links\pled.exe",
            "winget",
        ),
        (
            r"C:\ProgramData\chocolatey\lib\pled\tools\pled.exe",
            "Chocolatey",
        ),
        (r"C:\ProgramData\chocolatey\bin\pled.exe", "Chocolatey"),
        (r"C:\Program Files\Pled\pled.exe", "Pled Setup"),
        (r"C:\Program Files (x86)\Pled\pled.exe", "Pled Setup"),
    ] {
        assert_eq!(windows_owner(path, true), Some(owner), "{path}");
        let reason = NotReplaceable::Managed {
            path: path.into(),
            owner: owner.into(),
        };
        assert_eq!(reason.update_source(), UpdateSource::Managed(owner.into()));
        assert_eq!(reason.update_source().command(), None);
    }
}

#[test]
fn a_windows_user_install_is_replaceable() {
    use super::target::windows_owner;
    let path = r"C:\Users\me\AppData\Local\Programs\Pled\pled.exe";
    assert_eq!(windows_owner(path, true), None);
    // Case and separator do not matter on NTFS.
    assert_eq!(
        windows_owner(r"c:/program files/windowsapps/x/pled.exe", true),
        Some("Microsoft Store")
    );
}

#[test]
fn windows_owners_are_not_checked_elsewhere() {
    use super::target::windows_owner;
    assert_eq!(
        windows_owner(r"C:\Program Files\Pled\pled.exe", false),
        None
    );
}
