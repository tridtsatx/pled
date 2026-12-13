use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;

fn os(s: &str) -> OsString {
    OsString::from(s)
}

fn pairs(vars: &Vars) -> Vec<(&str, &str)> {
    vars.iter()
        .map(|(k, v)| (k.to_str().unwrap_or("?"), v.to_str().unwrap_or("?")))
        .collect()
}

#[test]
fn parse_handles_newlines_equals_and_empty_values() {
    let mut out = b"motd line\n".to_vec();
    out.extend_from_slice(SENTINEL);
    out.extend_from_slice(b"A=1\0MULTI=x\ny\0EQ=a=b=c\0EMPTY=\0");
    let vars = parse_env_output(&out).expect("sentinel present");
    assert_eq!(
        pairs(&vars),
        [
            ("A", "1"),
            ("MULTI", "x\ny"),
            ("EQ", "a=b=c"),
            ("EMPTY", "")
        ]
    );
}

#[test]
fn parse_drops_rc_output_before_the_last_sentinel_and_junk_entries() {
    let mut out = b"X=junk\0".to_vec();
    out.extend_from_slice(SENTINEL);
    out.extend_from_slice(b"no equals sign\0=noname\0OK=1\0");
    let vars = parse_env_output(&out).expect("sentinel present");
    assert_eq!(pairs(&vars), [("OK", "1")]);
}

#[test]
fn parse_without_sentinel_is_none() {
    assert!(parse_env_output(b"A=1\0B=2\0").is_none());
}

#[test]
fn select_drops_process_state_and_keeps_the_profile() {
    let vars = vec![
        (os("PATH"), os("/opt/homebrew/bin:/usr/bin")),
        (os("PWD"), os("/Users/me")),
        (os("OLDPWD"), os("/")),
        (os("SHLVL"), os("2")),
        (os("_"), os("/usr/bin/env")),
        (os("TERM"), os("xterm-256color")),
        (os("TERM_PROGRAM"), os("Apple_Terminal")),
        (os("__CF_USER_TEXT_ENCODING"), os("0x1F5:0:0")),
        (os("PLED_LOG"), os("trace")),
        (os("PLED_HOME"), os("/profile/home")),
        (os("PLED_LOGIN_ENV"), os("0")),
        (os("CARGO_HOME"), os("/Users/me/.cargo")),
    ];
    let kept = select_importable(vars, |name| name == "PLED_LOG");
    let names: Vec<_> = kept.iter().filter_map(|(k, _)| k.to_str()).collect();
    assert_eq!(names, ["PATH", "PLED_HOME", "CARGO_HOME"]);
}

#[test]
fn select_skips_non_utf8_names() {
    let name = OsString::from_vec(vec![0xff, b'X']);
    assert!(select_importable(vec![(name, os("1"))], |_| false).is_empty());
}

#[test]
fn should_load_only_on_macos_without_a_terminal() {
    assert!(
        !should_load(true, false, false, None, false, false),
        "not started by launchd (ssh, a pipe, a script)"
    );
    let none: Option<&OsStr> = None;
    assert!(should_load(true, false, false, none, false, true));
    assert!(should_load(
        true,
        false,
        false,
        Some(OsStr::new("")),
        false,
        true
    ));
    assert!(
        !should_load(false, false, false, none, false, true),
        "linux"
    );
    assert!(
        !should_load(true, true, false, none, false, true),
        "stdin tty"
    );
    assert!(
        !should_load(true, false, true, none, false, true),
        "stdout tty"
    );
    assert!(
        !should_load(true, false, false, Some(OsStr::new("xterm")), false, true),
        "TERM set"
    );
    assert!(
        !should_load(true, false, false, none, true, true),
        "parent pled did it"
    );
}

#[test]
fn pick_shell_prefers_env_then_passwd_then_zsh() {
    let p = |s: &str| Some(PathBuf::from(s));
    assert_eq!(
        pick_shell(Some(os("/bin/fish")), p("/bin/bash")),
        Path::new("/bin/fish")
    );
    assert_eq!(
        pick_shell(Some(os("fish")), p("/bin/bash")),
        Path::new("/bin/bash")
    );
    assert_eq!(pick_shell(None, p("/bin/bash")), Path::new("/bin/bash"));
    assert_eq!(pick_shell(Some(os("")), None), Path::new("/bin/zsh"));
}

/// Writing then executing a script races with a concurrent `fork` holding the write fd
/// (ETXTBSY); the lock keeps the tests from forking while a script is being written.
static SCRIPT_LOCK: Mutex<()> = Mutex::new(());

fn run_script(body: &str, cwd: &Path, timeout: Duration) -> anyhow::Result<Vars> {
    let _guard = SCRIPT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("fake-shell");
    std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).expect("write script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    load_from(&script, cwd, timeout)
}

#[test]
fn load_from_reads_a_fake_shell_and_runs_in_the_given_cwd() {
    let cwd = tempfile::tempdir().expect("cwd");
    let body = r#"printf 'banner\n'
printf '\0__PLED_ENV__\0'
printf 'FOO=bar\0MULTI=a\nb=c\0CWD=%s\0ARGS=%s\0' "$(pwd -P)" "$*""#;
    let vars = run_script(body, cwd.path(), Duration::from_secs(10)).expect("loaded");
    let get = |name: &str| {
        vars.iter()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| v.to_str())
            .map(str::to_owned)
    };
    assert_eq!(get("FOO").as_deref(), Some("bar"));
    assert_eq!(get("MULTI").as_deref(), Some("a\nb=c"));
    let real = cwd.path().canonicalize().expect("canonical");
    assert_eq!(get("CWD").as_deref(), real.to_str());
    assert!(get("ARGS").is_some_and(|a| a.starts_with("-l -i -c ")));
}

#[test]
fn load_from_kills_a_hanging_shell_and_its_children() {
    let started = Instant::now();
    let error = run_script("sleep 30", Path::new("/"), Duration::from_millis(300))
        .expect_err("must time out");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
    assert!(format!("{error:#}").contains("did not finish"), "{error:#}");
}

#[test]
fn load_from_reports_a_shell_that_prints_nothing_useful() {
    let error =
        run_script("echo hello", Path::new("/"), Duration::from_secs(10)).expect_err("no sentinel");
    assert!(format!("{error:#}").contains("no environment"), "{error:#}");
}

#[test]
fn load_from_reports_a_missing_shell() {
    let error = load_from(Path::new("/nonexistent/shell"), Path::new("/"), TIMEOUT)
        .expect_err("cannot start");
    assert!(format!("{error:#}").contains("cannot start"), "{error:#}");
}
