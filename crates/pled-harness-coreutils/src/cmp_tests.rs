use std::fs;

use crate::test_util::run_in;

fn two(a: &[u8], b: &[u8], args: &[&str]) -> crate::UtilOutput {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a"), a).expect("write");
    fs::write(dir.path().join("b"), b).expect("write");
    let mut all: Vec<&str> = args.to_vec();
    all.extend(["a", "b"]);
    run_in(dir.path(), "cmp", &all, None)
}

#[test]
fn identical_files_are_silent() {
    let out = two(b"abc\n", b"abc\n", &[]);
    assert_eq!((out.code, out.stdout.len(), out.stderr.len()), (0, 0, 0));
}

#[test]
fn first_difference_is_reported_with_byte_and_line() {
    let out = two(b"ab\ncd\n", b"ab\nxd\n", &[]);
    assert_eq!(out.code, 1);
    assert_eq!(out.stdout_lossy(), "a b differ: byte 4, line 2\n");
    let out = two(b"ab\ncd\n", b"ab\nxd\n", &["-s"]);
    assert_eq!((out.code, out.stdout.len()), (1, 0));
}

#[test]
fn verbose_lists_every_difference_in_octal() {
    let out = two(b"abc", b"aXZ", &["-l"]);
    assert_eq!(out.code, 1);
    assert_eq!(out.stdout_lossy(), "2 142 130\n3 143 132\n");
}

#[test]
fn shorter_file_reports_eof() {
    let out = two(b"abc\n", b"abc\nmore\n", &[]);
    assert_eq!(out.code, 1);
    assert_eq!(out.stderr, "cmp: EOF on a after byte 4, in line 1\n");
    let out = two(b"", b"x", &[]);
    assert_eq!(out.stderr, "cmp: EOF on a which is empty\n");
}

#[test]
fn skip_and_limit() {
    assert_eq!(two(b"XXabc", b"abc", &["-i", "2:0"]).code, 0);
    assert_eq!(two(b"abcX", b"abcY", &["-n", "3"]).code, 0);
    assert_eq!(two(b"abcX", b"abcY", &["-n", "4"]).code, 1);
}

#[test]
fn trouble_exits_two() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run_in(dir.path(), "cmp", &["nope", "nope2"], None);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("nope"), "{}", out.stderr);
    assert_eq!(run_in(dir.path(), "cmp", &["x"], None).code, 2);
    assert_eq!(run_in(dir.path(), "cmp", &["-q", "x", "y"], None).code, 2);
}

#[test]
fn standard_input_is_dash() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a"), "hi").expect("write");
    let out = run_in(dir.path(), "cmp", &["-", "a"], Some("hi"));
    assert_eq!(out.code, 0, "{}", out.stderr);
}
