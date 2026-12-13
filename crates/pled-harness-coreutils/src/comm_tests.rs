use std::fs;

use crate::test_util::run_in;

fn comm(a: &str, b: &str, args: &[&str]) -> crate::UtilOutput {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a"), a).expect("write");
    fs::write(dir.path().join("b"), b).expect("write");
    let mut all: Vec<&str> = args.to_vec();
    all.extend(["a", "b"]);
    run_in(dir.path(), "comm", &all, None)
}

#[test]
fn three_columns() {
    let out = comm("a\nb\nd\n", "b\nc\nd\ne\n", &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout_lossy(), "a\n\t\tb\n\tc\n\t\td\n\te\n");
}

#[test]
fn suppressing_columns_shifts_the_rest() {
    let (a, b) = ("a\nb\nd\n", "b\nc\nd\n");
    assert_eq!(comm(a, b, &["-12"]).stdout_lossy(), "b\nd\n");
    assert_eq!(comm(a, b, &["-3"]).stdout_lossy(), "a\n\tc\n");
    assert_eq!(comm(a, b, &["-1", "-3"]).stdout_lossy(), "c\n");
    assert_eq!(comm(a, b, &["-23"]).stdout_lossy(), "a\n");
    assert_eq!(comm(a, b, &["-1"]).stdout_lossy(), "\tb\nc\n\td\n");
}

#[test]
fn custom_delimiter_and_missing_final_newline() {
    let out = comm("a\nx", "x\n", &["--output-delimiter=|"]);
    assert_eq!(out.stdout_lossy(), "a\n||x\n");
}

#[test]
fn unsorted_input_is_reported() {
    let out = comm("b\na\n", "a\nb\n", &[]);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.contains("file 1 is not in sorted order"),
        "{}",
        out.stderr
    );
    let out = comm("b\na\n", "a\nb\n", &["--nocheck-order"]);
    assert_eq!(out.code, 0);
}

#[test]
fn bad_usage_exits_two() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(run_in(dir.path(), "comm", &["a"], None).code, 2);
    assert_eq!(run_in(dir.path(), "comm", &["-4", "a", "b"], None).code, 2);
}
