//! The search runs against a set of file names, with `PATH` and `PATHEXT` given as data, so
//! the Windows rules are checked on every OS.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};

use super::*;

/// A `PATH` of `dirs`, in this OS's own separator.
fn path_of(dirs: &[&str]) -> OsString {
    std::env::join_paths(dirs).expect("directories without the separator")
}

/// `program` looked up in `dirs` with `pathext`, where exactly `files` exist.
fn find(program: &str, dirs: &[&str], pathext: Option<&str>, files: &[&str]) -> Option<PathBuf> {
    let files: HashSet<PathBuf> = files.iter().map(PathBuf::from).collect();
    resolve_with(
        Path::new(program),
        Some(&path_of(dirs)),
        pathext.map(OsStr::new),
        |candidate| files.contains(candidate),
    )
}

const DEFAULT: Option<&str> = Some(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.MSC");

#[test]
fn a_bare_name_finds_the_cmd_shim_and_not_the_script_beside_it() {
    let files = ["/n/claude", "/n/claude.cmd", "/n/claude.ps1"];
    assert_eq!(
        find("claude", &["/n"], DEFAULT, &files),
        Some(PathBuf::from("/n/claude.cmd"))
    );
}

#[test]
fn pathext_order_decides_between_exe_and_cmd_in_one_directory() {
    let files = ["/n/npx.exe", "/n/npx.cmd"];
    assert_eq!(
        find("npx", &["/n"], Some(".EXE;.CMD"), &files),
        Some(PathBuf::from("/n/npx.exe"))
    );
    assert_eq!(
        find("npx", &["/n"], Some(".CMD;.EXE"), &files),
        Some(PathBuf::from("/n/npx.cmd"))
    );
}

#[test]
fn an_earlier_path_directory_beats_an_earlier_extension() {
    // `cmd.exe` goes directory by directory: the .cmd in the first one wins over the .exe in the second.
    let files = ["/first/claude.cmd", "/second/claude.exe"];
    assert_eq!(
        find("claude", &["/first", "/second"], DEFAULT, &files),
        Some(PathBuf::from("/first/claude.cmd"))
    );
}

#[test]
fn a_file_without_an_extension_alone_is_not_a_program() {
    assert_eq!(find("claude", &["/n"], DEFAULT, &["/n/claude"]), None);
}

#[test]
fn extensions_no_process_can_be_created_from_are_skipped() {
    let files = ["/n/agy.vbs", "/n/agy.js", "/n/agy.ps1", "/n/agy.msc"];
    assert_eq!(find("agy", &["/n"], DEFAULT, &files), None);
}

#[test]
fn a_written_extension_is_tried_as_it_is_first() {
    let files = ["/n/agy.cmd"];
    assert_eq!(
        find("agy.cmd", &["/n"], DEFAULT, &files),
        Some(PathBuf::from("/n/agy.cmd"))
    );
    // Not startable, so it only gets extensions appended, as `cmd.exe` does.
    assert_eq!(
        find(
            "python3.11",
            &["/n"],
            DEFAULT,
            &["/n/python3.11", "/n/python3.11.exe"]
        ),
        Some(PathBuf::from("/n/python3.11.exe"))
    );
    assert_eq!(
        find("python3.11", &["/n"], DEFAULT, &["/n/python3.11"]),
        None
    );
}

#[test]
fn a_name_with_a_directory_is_looked_up_there_only() {
    let files = ["/elsewhere/claude.cmd", "/n/claude.cmd"];
    assert_eq!(
        find("/elsewhere/claude", &["/n"], DEFAULT, &files),
        Some(PathBuf::from("/elsewhere/claude.cmd"))
    );
    assert_eq!(
        find("/elsewhere/claude", &["/n"], DEFAULT, &["/n/claude.cmd"]),
        None
    );
}

#[test]
fn the_current_directory_is_not_searched() {
    // An empty `PATH` entry means "here" to a shell; neither std nor this code runs that.
    let files = ["claude.cmd", "./claude.cmd"];
    let path = std::env::join_paths([PathBuf::new(), PathBuf::from("/n")]).expect("a path");
    let set: HashSet<PathBuf> = files.iter().map(PathBuf::from).collect();
    let found = resolve_with(Path::new("claude"), Some(&path), None, |c| set.contains(c));
    assert_eq!(found, None);
}

#[test]
fn a_missing_path_or_pathext_falls_back_sensibly() {
    // No PATH: a bare name has nowhere to be found; a name with a directory still works.
    assert_eq!(
        resolve_with(Path::new("claude"), None, None, |_| true),
        None
    );
    assert_eq!(
        resolve_with(Path::new("/n/claude"), None, None, |c| c
            == Path::new("/n/claude.exe")),
        Some(PathBuf::from("/n/claude.exe")),
        "the default PATHEXT has .exe"
    );
    // An empty PATHEXT leaves only names that carry their extension.
    assert_eq!(find("claude", &["/n"], Some(""), &["/n/claude.cmd"]), None);
    assert_eq!(
        find("claude.cmd", &["/n"], Some(""), &["/n/claude.cmd"]),
        Some(PathBuf::from("/n/claude.cmd"))
    );
}

#[test]
fn pathext_entries_are_forgiving_about_case_blanks_and_repeats() {
    let files = ["/n/x.cmd"];
    assert_eq!(
        find("x", &["/n"], Some(" .Exe ;; .CMD;.cmd"), &files),
        Some(PathBuf::from("/n/x.cmd"))
    );
}

#[test]
fn batch_files_are_cmd_and_bat_in_any_case() {
    for yes in ["a.cmd", "a.CMD", r"C:\npm\claude.Bat", "dir/a.bat"] {
        assert!(is_batch_file(Path::new(yes)), "{yes}");
    }
    for no in ["a.exe", "a", "a.cmd.exe", "cmd", "a.ps1"] {
        assert!(!is_batch_file(Path::new(no)), "{no}");
    }
}

#[test]
fn the_environment_is_read_by_name_without_case() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("claude.cmd"), "@echo off\r\n").expect("shim");
    let path = path_of(&[dir.path().to_str().expect("utf-8 tempdir")]);
    let env: Vec<(OsString, OsString)> = vec![
        ("Path".into(), path),
        ("pathext".into(), ".CMD".into()),
        ("Other".into(), "x".into()),
    ];
    let pairs = env.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str()));
    assert_eq!(
        resolve_in(Path::new("claude"), pairs),
        Some(dir.path().join("claude.cmd"))
    );
    assert_eq!(resolve_in(Path::new("claude"), std::iter::empty()), None);
}
