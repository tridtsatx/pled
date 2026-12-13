//! The registry-environment merge rule, tested on every platform (the registry read itself
//! is Windows-only; the merge must be the same decision Windows makes).

use std::ffi::OsString;

use super::{merge_registry_env, should_load_windows};

fn os(s: &str) -> OsString {
    OsString::from(s)
}

fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs.iter().map(|(k, v)| (os(k), os(v))).collect()
}

fn get<'a>(merged: &'a [(OsString, OsString)], name: &str) -> Option<&'a str> {
    merged
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .and_then(|(_, v)| v.to_str())
}

#[test]
fn the_user_wins_over_the_machine_and_path_is_appended() {
    let system = vars(&[
        ("Path", r"C:\Windows;C:\Windows\system32"),
        ("TEMP", r"C:\Windows\TEMP"),
        ("OS", "Windows_NT"),
    ]);
    let user = vars(&[
        ("Path", r"C:\Users\me\.cargo\bin"),
        ("TEMP", r"C:\Users\me\AppData\Local\Temp"),
    ]);
    let merged = merge_registry_env(system, user);
    assert_eq!(
        get(&merged, "PATH"),
        Some(r"C:\Windows;C:\Windows\system32;C:\Users\me\.cargo\bin"),
        "machine entries first, then the user's, as a new console gets them"
    );
    assert_eq!(
        get(&merged, "TEMP"),
        Some(r"C:\Users\me\AppData\Local\Temp"),
        "a non-Path name takes the user's value"
    );
    assert_eq!(get(&merged, "OS"), Some("Windows_NT"));
    assert_eq!(merged.len(), 3, "one entry per name, case-insensitively");
}

#[test]
fn a_user_path_without_a_machine_one_is_taken_as_is() {
    let merged = merge_registry_env(vars(&[]), vars(&[("PATH", r"C:\tools")]));
    assert_eq!(get(&merged, "PATH"), Some(r"C:\tools"));
}

#[test]
fn an_empty_machine_path_is_not_joined_with_a_leading_semicolon() {
    let merged = merge_registry_env(vars(&[("Path", "")]), vars(&[("Path", r"C:\tools")]));
    assert_eq!(get(&merged, "PATH"), Some(r"C:\tools"));
}

#[test]
fn the_service_accounts_username_is_dropped() {
    // HKLM's USERNAME is SYSTEM (the services' account), not the person at the console.
    let merged = merge_registry_env(vars(&[("USERNAME", "SYSTEM")]), vars(&[]));
    assert!(get(&merged, "USERNAME").is_none());
}

#[test]
fn should_load_windows_needs_no_terminal_and_no_marker() {
    use std::ffi::OsStr;
    assert!(should_load_windows(false, false, None, false));
    assert!(should_load_windows(
        false,
        false,
        Some(OsStr::new("")),
        false
    ));
    assert!(!should_load_windows(true, false, None, false), "stdin tty");
    assert!(!should_load_windows(false, true, None, false), "stdout tty");
    assert!(
        !should_load_windows(false, false, Some(OsStr::new("xterm")), false),
        "TERM set"
    );
    assert!(
        !should_load_windows(false, false, None, true),
        "parent did it"
    );
}

#[test]
fn an_explicit_pled_override_beats_the_registry() {
    let kept = super::keep_explicit_overrides(
        vars(&[
            ("PLED_HOME", "from-registry"),
            ("pled_other", "x"),
            ("PATH", "p"),
        ]),
        |name| name.eq_ignore_ascii_case("PLED_HOME"),
    );
    let names: Vec<_> = kept.iter().map(|(k, _)| k.to_str().unwrap_or("")).collect();
    assert_eq!(names, ["pled_other", "PATH"]);
}
