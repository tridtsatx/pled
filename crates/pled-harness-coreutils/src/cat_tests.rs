use std::fs;

use crate::test_util::{ok, run_in, sh};

#[test]
fn cat_concatenates() {
    assert_eq!(ok("cat", &[], "a\nb\n"), "a\nb\n");
    assert_eq!(ok("cat", &[], ""), "");
    assert_eq!(ok("cat", &["-"], "x"), "x");
}

#[test]
fn cat_files_in_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a"), "1\n").expect("write");
    fs::write(dir.path().join("b"), "2\n").expect("write");
    let out = run_in(dir.path(), "cat", &["a", "b"], None);
    assert_eq!(out.stdout_lossy(), "1\n2\n");
    let out = run_in(dir.path(), "cat", &["missing"], None);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("No such file"), "{}", out.stderr);
}

#[test]
fn cat_numbers_lines() {
    assert_eq!(
        ok("cat", &["-n"], "a\n\nb\n"),
        "     1\ta\n     2\t\n     3\tb\n"
    );
    assert_eq!(ok("cat", &["-b"], "a\n\nb\n"), "     1\ta\n\n     2\tb\n");
    assert_eq!(ok("cat", &["-n"], "a\nb"), "     1\ta\n     2\tb");
}

#[test]
fn cat_squeezes_blank_lines() {
    assert_eq!(ok("cat", &["-s"], "a\n\n\nb\n"), "a\n\nb\n");
}

#[test]
fn cat_shows_ends_tabs_and_controls() {
    assert_eq!(ok("cat", &["-E"], "a\nb\n"), "a$\nb$\n");
    assert_eq!(ok("cat", &["-T"], "a\tb\n"), "a^Ib\n");
    assert_eq!(ok("cat", &["-A"], "a\tb\n"), "a^Ib$\n");
    assert_eq!(ok("cat", &["-v"], "a\u{1}\u{7f}\n"), "a^A^?\n");
}

#[test]
fn cat_rejects_unknown_flags() {
    assert_eq!(sh("cat", &["-z"], Some("a")).1, 2);
}
