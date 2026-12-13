use std::path::{Path, PathBuf};

use super::*;

#[test]
fn the_base_is_pled_sh_unless_the_environment_names_an_http_server() {
    assert_eq!(base_from(None).expect("default"), "https://pled.sh");
    assert_eq!(base_from(Some("  ")).expect("blank"), "https://pled.sh");
    assert_eq!(
        base_from(Some("http://127.0.0.1:8080/")).expect("local"),
        "http://127.0.0.1:8080"
    );
    assert!(matches!(
        base_from(Some("file:///c:/x")),
        Err(InstallerError::BadBase(_))
    ));
}

#[test]
fn the_dir_is_the_environments_then_the_installed_one_then_programs_pled() {
    let local = Path::new("/home/u/AppData/Local");
    let default = local.join("Programs").join("Pled");
    let installed = || Some(PathBuf::from("/old/Pled"));
    assert_eq!(target_dir(None, None, Some(local)), Some(default.clone()));
    assert_eq!(
        target_dir(None, installed(), Some(local)),
        Some(PathBuf::from("/old/Pled"))
    );
    assert_eq!(
        target_dir(Some(Path::new("/opt/p")), installed(), Some(local)),
        Some(PathBuf::from("/opt/p"))
    );
    assert_eq!(
        target_dir(Some(Path::new("")), None, Some(local)),
        Some(default)
    );
    assert_eq!(target_dir(None, None, None), None);
}

#[test]
fn the_data_dirs_are_pled_under_both_roots() {
    let dirs = data_dirs(Some(Path::new("/r")), Some(Path::new("/l")));
    assert_eq!(
        dirs,
        vec![PathBuf::from("/r/Pled"), PathBuf::from("/l/Pled")]
    );
    assert_eq!(
        data_dirs(Some(Path::new("/same")), Some(Path::new("/same"))).len(),
        1
    );
}

fn plan(shortcut: bool, path: bool, links: bool) -> Plan {
    Plan {
        base: DEFAULT_BASE.into(),
        dir: PathBuf::from("C:/P"),
        shortcut,
        path,
        links,
    }
}

#[test]
fn the_extras_map_to_the_flags_install_ps1_and_pled_exe_share() {
    assert_eq!(
        plan(true, true, true).integration_args(),
        ["windows-integration", "install"]
    );
    // install.ps1's PLED_DESKTOP=0.
    assert_eq!(
        plan(false, true, false).integration_args(),
        [
            "windows-integration",
            "install",
            "--no-shortcut",
            "--no-url-handler"
        ]
    );
    assert_eq!(
        plan(true, false, true).integration_args(),
        ["windows-integration", "install", "--no-path"]
    );
    assert_eq!(
        plan(true, true, true).exe(),
        Path::new("C:/P").join("pled.exe")
    );
}

#[test]
fn uninstall_purges_only_when_asked() {
    assert_eq!(uninstall_args(false), ["windows-integration", "uninstall"]);
    assert_eq!(
        uninstall_args(true),
        ["windows-integration", "uninstall", "--purge"]
    );
}

#[test]
fn the_command_line_picks_the_mode_silence_and_help() {
    let args = |mode, silent, help| Args { mode, silent, help };
    assert_eq!(parse_args::<&str>(&[]), args(Mode::Install, false, false));
    assert_eq!(
        parse_args(&["--uninstall"]),
        args(Mode::Uninstall, false, false)
    );
    assert_eq!(
        parse_args(&["--silent", "--uninstall"]),
        args(Mode::Uninstall, true, false)
    );
    assert_eq!(parse_args(&["--silent"]), args(Mode::Install, true, false));
    for help in ["--help", "-h", "/?"] {
        assert!(parse_args(&[help]).help, "{help}");
    }
    assert_eq!(parse_args(&["--what"]), args(Mode::Install, false, false));
}

#[test]
fn sizes_read_in_mib() {
    assert_eq!(mib(35 * 1024 * 1024 + 512 * 1024), "35.5 MiB");
}
