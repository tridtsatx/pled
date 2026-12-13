use std::fs;

use crate::test_util::{ok, run_in, sh};

#[test]
fn pwd_prints_cwd_with_forward_slashes() {
    let root = if cfg!(windows) {
        std::path::Path::new("C:\\")
    } else {
        std::path::Path::new("/tmp")
    };
    let out = run_in(root, "pwd", &[], None);
    assert_eq!(
        out.stdout_lossy(),
        format!("{}\n", crate::platform::display(root))
    );
    let cwd = std::env::current_dir().expect("cwd");
    assert_eq!(
        ok("pwd", &[], ""),
        format!("{}\n", crate::platform::display(&cwd))
    );
    // Never a backslash, whatever the OS.
    assert!(!out.stdout_lossy().contains('\\'));
}

#[test]
fn true_and_false_set_the_exit_code() {
    assert_eq!(sh("true", &[], None).1, 0);
    assert_eq!(sh("false", &[], None).1, 1);
    assert_eq!(sh("true", &["-x"], None).1, 2);
}

#[test]
fn test_primaries() {
    assert_eq!(sh("test", &["-z", ""], None).1, 0);
    assert_eq!(sh("test", &["-n", "x"], None).1, 0);
    assert_eq!(sh("test", &["-z", "x"], None).1, 1);
    assert_eq!(sh("test", &["a", "=", "a"], None).1, 0);
    assert_eq!(sh("test", &["a", "!=", "b"], None).1, 0);
    assert_eq!(sh("test", &["2", "-gt", "1"], None).1, 0);
    assert_eq!(sh("test", &["2", "-lt", "1"], None).1, 1);
    assert_eq!(sh("test", &["!", "2", "-lt", "1"], None).1, 0);
}

#[test]
fn test_file_primaries() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("f"), "x").expect("write");
    fs::create_dir(dir.path().join("d")).expect("mkdir");
    let t = |args: &[&str]| run_in(dir.path(), "test", args, None).code;
    assert_eq!(t(&["-e", "f"]), 0);
    assert_eq!(t(&["-f", "f"]), 0);
    assert_eq!(t(&["-d", "f"]), 1);
    assert_eq!(t(&["-d", "d"]), 0);
    assert_eq!(t(&["-s", "f"]), 0);
    assert_eq!(t(&["-e", "nope"]), 1);
}

#[test]
fn bracket_requires_the_closing_bracket() {
    assert_eq!(sh("[", &["-f", "Cargo.toml", "]"], None).1, 0);
    assert_eq!(sh("[", &["-f", "Cargo.toml"], None).1, 2);
    assert_eq!(sh("[", &["x", "=", "y", "]"], None).1, 1);
}

#[test]
fn test_rejects_unsupported_forms() {
    assert_eq!(sh("test", &["a", "-a", "b"], None).1, 2);
    assert_eq!(sh("test", &["-Q", "x"], None).1, 2);
    assert_eq!(sh("test", &["1", "-eq", "x"], None).1, 2);
}

#[test]
fn printenv_reads_variables() {
    let out = run_in(std::path::Path::new("."), "printenv", &["PATH"], None);
    assert_eq!(out.code, 0);
    assert_eq!(
        out.stdout_lossy(),
        format!("{}\n", std::env::var("PATH").expect("PATH"))
    );
    assert_eq!(sh("printenv", &["DEFINITELY_NOT_SET_12345"], None).1, 1);
}

#[test]
fn env_prints_and_runs_a_utility() {
    let all = run_in(std::path::Path::new("."), "env", &[], None);
    assert!(all.stdout_lossy().contains("PATH="));
    let filtered = run_in(std::path::Path::new("."), "env", &["-u", "PATH"], None);
    assert!(
        !filtered
            .stdout_lossy()
            .lines()
            .any(|l| l.starts_with("PATH=")),
        "{}",
        filtered.stdout_lossy()
    );
    let assigned = run_in(std::path::Path::new("."), "env", &["FOO=bar"], None);
    assert!(assigned.stdout_lossy().contains("FOO=bar\n"));
    // The command runs with the real environment (no overlay; documented limit).
    let out = run_in(std::path::Path::new("."), "env", &["echo", "x"], None);
    assert_eq!(out.stdout_lossy(), "x\n");
    // No global mutation: a variable named only in the assignment list stays unset.
    assert!(std::env::var_os("FOO").is_none());
}

#[test]
fn env_rejects_unknown_commands() {
    let out = run_in(std::path::Path::new("."), "env", &["not-a-utility"], None);
    assert_eq!(out.code, 2);
}

#[cfg(not(windows))]
#[test]
fn which_finds_sh() {
    let out = run_in(std::path::Path::new("."), "which", &["sh"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stdout_lossy().starts_with('/'),
        "{}",
        out.stdout_lossy()
    );
    assert_eq!(sh("which", &["no-such-binary-xyz"], None).1, 1);
}

#[test]
fn date_formats_utc() {
    let out = run_in(std::path::Path::new("."), "date", &["-u", "+%Y"], None);
    assert_eq!(out.code, 0);
    let year: i64 = out.stdout_lossy().trim().parse().expect("year");
    assert!(year >= 2026, "{year}");
    assert_eq!(sh("date", &["+%Q"], None).1, 2);
    assert_eq!(sh("date", &["now"], None).1, 2);
}

#[test]
fn sleep_accepts_fractions_and_rejects_garbage() {
    assert_eq!(sh("sleep", &["0"], None).1, 0);
    assert_eq!(sh("sleep", &["0.001"], None).1, 0);
    assert_eq!(sh("sleep", &["x"], None).1, 2);
    assert_eq!(sh("sleep", &[], None).1, 2);
}

#[test]
fn xargs_batches_arguments() {
    let out = run_in(
        std::path::Path::new("."),
        "xargs",
        &["echo"],
        Some("a b c\n"),
    );
    assert_eq!(out.stdout_lossy(), "a b c\n");
    let out = run_in(
        std::path::Path::new("."),
        "xargs",
        &["-n", "2", "echo"],
        Some("a b c"),
    );
    assert_eq!(out.stdout_lossy(), "a b\nc\n");
    let out = run_in(
        std::path::Path::new("."),
        "xargs",
        &["-0", "echo"],
        Some("a\0b\0"),
    );
    assert_eq!(out.stdout_lossy(), "a b\n");
    let out = run_in(
        std::path::Path::new("."),
        "xargs",
        &["-r", "echo"],
        Some(""),
    );
    assert_eq!(out.stdout_lossy(), "");
    let out = run_in(
        std::path::Path::new("."),
        "xargs",
        &["not-a-utility"],
        Some("a"),
    );
    assert_eq!(out.code, 2);
}

#[test]
fn xargs_quotes_group_words() {
    let out = run_in(
        std::path::Path::new("."),
        "xargs",
        &["echo"],
        Some("'a b' c\\ d"),
    );
    assert_eq!(out.stdout_lossy(), "a b c d\n");
}
