use pled_harness_update::Release;

use super::*;

fn release(version: &str, variant: &str) -> Release {
    Release {
        name: format!("pled-harness-{version}-x86_64-{variant}.exe"),
        version: version.into(),
        variant: variant.into(),
        size: None,
        sha256: None,
    }
}

#[test]
fn the_newest_build_of_the_cpus_variant_is_offered() {
    let releases = [
        release("1.2.0", "windows-v3"),
        release("1.10.0", "windows-v3"),
        release("2.0.0", "windows-v2"),
    ];
    assert_eq!(
        pick(&releases, "windows-v3", "https://pled.sh")
            .expect("v3")
            .version,
        "1.10.0"
    );
    assert_eq!(
        pick(&releases, "windows-v2", "https://pled.sh")
            .expect("v2")
            .version,
        "2.0.0"
    );
}

#[test]
fn no_build_for_the_variant_is_an_error_naming_it() {
    let err = pick(&[release("1.2.0", "windows-v3")], "windows-v2", "http://x").expect_err("none");
    assert!(
        matches!(&err, InstallerError::NoBuild { variant, base } if variant == "windows-v2" && base == "http://x"),
        "{err:?}"
    );
}

#[test]
fn progress_moves_in_thousandths_and_needs_a_size() {
    assert_eq!(permille(0, Some(200)), Some(0));
    assert_eq!(permille(100, Some(200)), Some(500));
    assert_eq!(permille(300, Some(200)), Some(1000));
    assert_eq!(permille(5, None), None);
    assert_eq!(permille(5, Some(0)), None);
}

#[test]
fn an_avx2_cpu_gets_the_baseline_build_while_no_avx2_build_is_published() {
    let releases = [release("1.2.0", "windows-v2")];
    let picked = pick(&releases, "windows-v3", "https://pled.sh").expect("fallback");
    assert_eq!(picked.variant, "windows-v2");
    // A newer AVX2 build wins over the baseline one as soon as it exists.
    let releases = [
        release("1.2.0", "windows-v2"),
        release("1.1.0", "windows-v3"),
    ];
    let picked = pick(&releases, "windows-v3", "https://pled.sh").expect("v3");
    assert_eq!(picked.variant, "windows-v3");
}

#[test]
fn setup_refuses_a_foreign_exe_before_download_or_uninstall() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("AppData/Local/Programs/Pled");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("pled.exe");
    let ide = b"MZ\0Pled IDE\0pled://\0windows-integration";
    std::fs::write(&exe, ide).unwrap();
    let plan = Plan {
        base: "invalid:must-not-download".into(),
        dir: dir.clone(),
        shortcut: true,
        path: true,
        links: true,
    };
    let err = runtime
        .block_on(install(
            &reqwest::Client::new(),
            plan,
            release("1.2.0", "windows-v3"),
            |_| panic!("started installing over the IDE"),
        ))
        .unwrap_err();
    assert!(
        matches!(&err, InstallerError::ForeignExe(path) if path == &exe),
        "{err}"
    );
    assert!(err.to_string().contains(&exe.display().to_string()));
    assert!(err.to_string().contains("Pled Harness"));
    for purge in [false, true] {
        let err = runtime.block_on(uninstall(dir.clone(), purge)).unwrap_err();
        assert!(
            matches!(&err, InstallerError::ForeignExe(path) if path == &exe),
            "{err}"
        );
    }
    assert_eq!(std::fs::read(&exe).unwrap(), ide);
    assert!(!dir.join("pled.exe.old").exists());
}

#[test]
fn only_harness_can_be_replaced_and_only_safe_versions_can_uninstall() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("pled.exe");
    assert_eq!(check_exe(&exe).unwrap(), Ownership::Missing);
    let mut image = b"MZ\0mcp-bridge\0".to_vec();
    image.resize(65530, 0xff);
    image.extend_from_slice(b"windows-integration\0");
    std::fs::write(&exe, image).unwrap();
    assert_eq!(check_exe(&exe).unwrap(), Ownership::Ours);

    let legacy = b"Usage: pled windows-integration install [OPTIONS]\r\n  --no-path\r\n";
    for purge in [false, true] {
        assert!(matches!(
            safe_uninstall_args(legacy, purge),
            Err(InstallerError::UnsafeUninstall)
        ));
    }
    let help = b"Options:\r\n  --check-only     Check for conflicts\r\n";
    assert_eq!(
        safe_uninstall_args(help, true).unwrap(),
        ["windows-integration", "uninstall", "--purge"]
    );
    assert_eq!(
        safe_uninstall_args(help, false).unwrap(),
        ["windows-integration", "uninstall"]
    );
}

#[cfg(unix)]
#[test]
fn even_a_link_to_harness_is_not_an_installer_owned_exe() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("pled.exe");
    let real = dir.path().join("other.exe");
    std::os::unix::fs::symlink(&real, &exe).unwrap();
    assert!(matches!(
        check_exe(&exe),
        Err(InstallerError::ForeignExe(_))
    ));
    std::fs::write(&real, b"MZ\0windows-integration\0mcp-bridge").unwrap();
    assert!(matches!(
        check_exe(&exe),
        Err(InstallerError::ForeignExe(_))
    ));
}

#[test]
fn uninstalling_a_folder_without_pled_changes_nothing() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let dir = tempfile::tempdir().expect("dir");
    let result = runtime.block_on(uninstall(dir.path().to_path_buf(), false));
    assert!(
        matches!(&result, Err(InstallerError::NotInstalled(at)) if at == dir.path()),
        "{result:?}"
    );
}
