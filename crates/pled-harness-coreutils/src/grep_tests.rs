use std::fs;

use crate::test_util::{ok, run_in, sh};

#[test]
fn grep_filters_lines() {
    assert_eq!(ok("grep", &["b"], "a\nb\nc\n"), "b\n");
    assert_eq!(ok("grep", &["^b"], "a\nb\nba\n"), "b\nba\n");
    assert_eq!(ok("grep", &["-v", "b"], "a\nb\nc\n"), "a\nc\n");
    assert_eq!(ok("grep", &["-i", "B"], "a\nb\n"), "b\n");
    assert_eq!(ok("grep", &["-c", "a"], "a\nab\nb\n"), "2\n");
    assert_eq!(ok("grep", &["-n", "b"], "a\nb\n"), "2:b\n");
    assert_eq!(ok("grep", &["-l", "b"], "a\nb\n"), "(standard input)\n");
    assert_eq!(sh("grep", &["-l", "b"], Some("a\n")).1, 1, "no match");
}

#[test]
fn grep_matches_logical_lines_of_crlf_files() {
    assert_eq!(ok("grep", &["b$"], "a\r\nb\r\n"), "b\n");
    assert_eq!(ok("grep", &["-c", "b"], "a\r\nb\r\n"), "1\n");
    assert_eq!(ok("grep", &["-x", "b"], "b\r\n"), "b\n");
}

#[test]
fn grep_fixed_extended_word_and_line() {
    assert_eq!(ok("grep", &["-F", "a.b"], "a.b\naxb\n"), "a.b\n");
    assert_eq!(ok("grep", &["a.b"], "a.b\naxb\n"), "a.b\naxb\n");
    assert_eq!(ok("grep", &["-E", "a|b"], "a\nc\n"), "a\n");
    assert_eq!(ok("grep", &["-w", "cat"], "cat\nconcatenate\n"), "cat\n");
    assert_eq!(ok("grep", &["-x", "cat"], "cat\ncats\n"), "cat\n");
}

#[test]
fn grep_exit_codes() {
    assert_eq!(sh("grep", &["x"], Some("y\n")).1, 1);
    assert_eq!(sh("grep", &["x"], Some("x\n")).1, 0);
    assert_eq!(sh("grep", &["-q", "x"], Some("x\n")).1, 0);
    assert_eq!(sh("grep", &["-q", "x"], Some("y\n")).1, 1);
    // A bare `(` is a literal in BRE (GNU grep): valid, no match, exit 1.
    assert_eq!(sh("grep", &["("], Some("y\n")).1, 1);
    assert_eq!(sh("grep", &["("], Some("a(b\n")).1, 0);
    assert_eq!(sh("grep", &["-E", "("], Some("y\n")).1, 2);
    assert_eq!(sh("grep", &[], Some("y\n")).1, 2);
}

#[test]
fn grep_over_files_names_them() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a.txt"), "x\n").expect("write");
    fs::write(dir.path().join("b.txt"), "y\n").expect("write");
    let out = run_in(dir.path(), "grep", &["x", "a.txt", "b.txt"], None);
    assert_eq!(out.stdout_lossy(), "a.txt:x\n");
    let out = run_in(dir.path(), "grep", &["-h", "x", "a.txt", "b.txt"], None);
    assert_eq!(out.stdout_lossy(), "x\n");
    let out = run_in(dir.path(), "grep", &["-r", "y"], None);
    assert_eq!(out.stdout_lossy(), "b.txt:y\n");
    let out = run_in(dir.path(), "grep", &["x", "nope"], None);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("nope"), "{}", out.stderr);
}

#[test]
fn grep_only_matching_and_max_count() {
    assert_eq!(ok("grep", &["-o", "a"], "aba\n"), "a\na\n");
    assert_eq!(ok("grep", &["-m", "1", "a"], "a\na\n"), "a\n");
}

#[test]
fn grep_rejects_unknown_flags() {
    assert_eq!(sh("grep", &["-Z", "a"], Some("a\n")).1, 2);
}

#[test]
fn context_lines_use_dash_and_group_separator() {
    let input = "1\n2\nhit\n4\n5\n6\n7\nhit\n9\n";
    assert_eq!(ok("grep", &["-A1", "hit"], input), "hit\n4\n--\nhit\n9\n");
    assert_eq!(ok("grep", &["-B1", "hit"], input), "2\nhit\n--\n7\nhit\n");
    assert_eq!(
        ok("grep", &["-n", "-C1", "hit"], input),
        "2-2\n3:hit\n4-4\n--\n7-7\n8:hit\n9-9\n"
    );
    // adjacent groups merge: no separator
    assert_eq!(
        ok("grep", &["-C2", "hit"], input),
        "1\n2\nhit\n4\n5\n6\n7\nhit\n9\n"
    );
    assert_eq!(ok("grep", &["-1", "hit"], "a\nhit\nb\n"), "a\nhit\nb\n");
    assert_eq!(
        ok("grep", &["-A1", "--no-group-separator", "hit"], input),
        "hit\n4\nhit\n9\n"
    );
    assert_eq!(
        ok("grep", &["-A1", "--group-separator=##", "hit"], input),
        "hit\n4\n##\nhit\n9\n"
    );
}

#[test]
fn context_with_files_max_count_and_invert() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a"), "x\nhit\ny\n").expect("write");
    fs::write(dir.path().join("b"), "hit\nz\n").expect("write");
    let out = run_in(dir.path(), "grep", &["-A1", "hit", "a", "b"], None);
    assert_eq!(out.stdout_lossy(), "a:hit\na-y\n--\nb:hit\nb-z\n");
    assert_eq!(
        ok("grep", &["-m1", "-A1", "hit"], "hit\nhit\nq\n"),
        "hit\nhit\n"
    );
    assert_eq!(ok("grep", &["-v", "-A1", "b"], "a\nb\nc\n"), "a\nb\nc\n");
    assert_eq!(sh("grep", &["-A", "x", "a"], Some("a\n")).1, 2);
}

#[test]
fn backreferences_match() {
    assert_eq!(ok("grep", &["\\(.\\)\\1"], "ab\naab\n"), "aab\n");
    assert_eq!(ok("grep", &["-E", "(.)\\1"], "ab\nxyyz\n"), "xyyz\n");
    assert_eq!(
        ok("grep", &["-E", "^(.+) \\1$"], "ab ab\nab ac\n"),
        "ab ab\n"
    );
    assert_eq!(ok("grep", &["-o", "-E", "(a)\\1"], "aaa\n"), "aa\n");
}

#[test]
fn several_patterns_and_bre_context_rules() {
    assert_eq!(ok("grep", &["-e", "a", "-e", "c"], "a\nb\nc\n"), "a\nc\n");
    assert_eq!(ok("grep", &["a\nc"], "a\nb\nc\n"), "a\nc\n");
    assert_eq!(ok("grep", &["a+"], "aa\na+\n"), "a+\n");
    assert_eq!(ok("grep", &["a\\+b"], "aab\na+b\n"), "aab\n");
    assert_eq!(ok("grep", &["-E", "a{2}"], "a\naa\n"), "aa\n");
    assert_eq!(ok("grep", &["a{2}"], "aa\na{2}\n"), "a{2}\n");
    assert_eq!(
        ok("grep", &["-o", "-e", "ab", "-e", "b"], "abb\n"),
        "ab\nb\n"
    );
}

#[test]
fn with_filename_labels_stdin_like_gnu() {
    let (out, _) = crate::test_util::sh("grep", &["-H", "one"], Some("one\n"));
    assert_eq!(out, "(standard input):one\n");
}
