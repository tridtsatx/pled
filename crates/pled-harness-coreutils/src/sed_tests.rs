use crate::regex_posix::bre_to_rust;
use crate::test_util::{ok, run_in, sh};

#[test]
fn substitute_first_and_global() {
    assert_eq!(ok("sed", &["s/a/b/"], "banana\n"), "bbnana\n");
    assert_eq!(ok("sed", &["s/a/b/g"], "banana\n"), "bbnbnb\n");
    assert_eq!(ok("sed", &["s/a/b/"], ""), "");
}

#[test]
fn substitute_with_groups_and_ampersand() {
    assert_eq!(
        ok("sed", &["-E", "s/(a)(n)/\\2\\1/"], "banana\n"),
        "bnaana\n"
    );
    assert_eq!(
        ok("sed", &["-E", "s/(a)(n)/\\2\\1/g"], "banana\n"),
        "bnanaa\n"
    );
    assert_eq!(ok("sed", &["s/b/[&]/"], "abc\n"), "a[b]c\n");
    assert_eq!(ok("sed", &["s/b/\\&/"], "abc\n"), "a&c\n");
}

#[test]
fn basic_regex_syntax_is_translated() {
    assert_eq!(
        ok("sed", &["s/\\(a\\)\\(n\\)/\\2\\1/"], "banana\n"),
        "bnaana\n"
    );
    assert_eq!(ok("sed", &["s/(x)/[&]/"], "f(x)\n"), "f[(x)]\n");
    assert_eq!(bre_to_rust("a\\+b"), "a+b");
    assert_eq!(bre_to_rust("a+b"), "a\\+b");
    assert_eq!(bre_to_rust("[a(]"), "[a(]");
}

#[test]
fn delimiters_flags_and_unicode() {
    assert_eq!(ok("sed", &["s|/|-|"], "a/b\n"), "a-b\n");
    assert_eq!(ok("sed", &["s/\\//-/"], "a/b\n"), "a-b\n");
    assert_eq!(ok("sed", &["s/A/x/I"], "a\n"), "x\n");
    assert_eq!(ok("sed", &["s/é/e/g"], "café\n"), "cafe\n");
    assert_eq!(ok("sed", &["s/a/b/"], "a\r\n"), "b\r\n");
    assert_eq!(ok("sed", &["s/b/X/"], "a\nb"), "a\nX");
}

#[test]
fn line_and_range_addresses() {
    assert_eq!(ok("sed", &["-n", "2p"], "a\nb\nc\n"), "b\n");
    assert_eq!(ok("sed", &["-n", "2,3p"], "a\nb\nc\nd\n"), "b\nc\n");
    assert_eq!(ok("sed", &["2d"], "a\nb\nc\n"), "a\nc\n");
    assert_eq!(ok("sed", &["$d"], "a\nb\nc\n"), "a\nb\n");
    assert_eq!(ok("sed", &["/b/d"], "a\nb\nc\n"), "a\nc\n");
    assert_eq!(ok("sed", &["1!d"], "a\nb\n"), "a\n");
    assert_eq!(ok("sed", &["/a/,/c/d"], "x\na\nb\nc\ny\n"), "x\ny\n");
    assert_eq!(ok("sed", &["2s/b/X/"], "b\nb\n"), "b\nX\n");
}

#[test]
fn print_flag_and_quiet() {
    assert_eq!(ok("sed", &["-n", "s/a/b/p"], "a\nc\n"), "b\n");
    assert_eq!(ok("sed", &["p"], "a\n"), "a\na\n");
}

#[test]
fn several_commands() {
    assert_eq!(ok("sed", &["-e", "s/a/b/", "-e", "s/b/c/"], "a\n"), "c\n");
    assert_eq!(ok("sed", &["s/a/b/;s/b/c/"], "a\n"), "c\n");
}

#[test]
fn sed_reads_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("f"), "a\nb\n").expect("write");
    let out = run_in(dir.path(), "sed", &["-n", "2p", "f"], None);
    assert_eq!(out.stdout_lossy(), "b\n");
}

#[test]
fn unsupported_things_exit_two() {
    assert_eq!(sh("sed", &["y/a/"], Some("a\n")).1, 2);
    assert_eq!(sh("sed", &["y/ab/c/"], Some("a\n")).1, 2);
    assert_eq!(sh("sed", &["q"], Some("a\n")).1, 2);
    assert_eq!(sh("sed", &["-i", "s/a/b/"], Some("a\n")).1, 2, "no files");
    assert_eq!(sh("sed", &["s/a/b/x"], Some("a\n")).1, 2);
    assert_eq!(sh("sed", &[], Some("a\n")).1, 2);
    assert_eq!(sh("sed", &["s/(/x/"], Some("a\n")).1, 0);
    assert_eq!(sh("sed", &["-E", "s/(/x/"], Some("a\n")).1, 2);
    assert_eq!(sh("sed", &["s/a"], Some("a\n")).1, 2);
}

#[test]
fn nth_occurrence_flag() {
    assert_eq!(ok("sed", &["s/a/X/2"], "banana\n"), "banXna\n");
    assert_eq!(ok("sed", &["s/a/X/2g"], "banana\n"), "banXnX\n");
    assert_eq!(ok("sed", &["s/a/X/9"], "banana\n"), "banana\n");
    assert_eq!(ok("sed", &["s/x*/-/2"], "abc\n"), "a-bc\n");
    assert_eq!(sh("sed", &["s/a/X/0"], Some("a\n")).1, 2);
}

#[test]
fn empty_matches_follow_gnu() {
    assert_eq!(ok("sed", &["s/x*/-/g"], "abc\n"), "-a-b-c-\n");
    assert_eq!(ok("sed", &["s/b*/-/g"], "abc\n"), "-a-c-\n");
}

#[test]
fn translate_command() {
    assert_eq!(ok("sed", &["y/abc/xyz/"], "aabbcc\n"), "xxyyzz\n");
    assert_eq!(ok("sed", &["y/\\//|/"], "a/b\n"), "a|b\n");
    assert_eq!(ok("sed", &["y/a\\\\/bc/"], "a\\\n"), "bc\n");
    assert_eq!(ok("sed", &["2y/a/b/"], "a\na\n"), "a\nb\n");
    assert_eq!(ok("sed", &["y/\\n/ /"], "a\n"), "a\n");
}

#[test]
fn bre_and_ere_differ() {
    // BRE: `+ ? | ( ) { }` are literal, the escaped forms are operators.
    assert_eq!(ok("sed", &["s/a+/X/"], "aa a+\n"), "aa X\n");
    assert_eq!(ok("sed", &["s/a\\+/X/"], "aa a+\n"), "X a+\n");
    assert_eq!(ok("sed", &["-E", "s/a+/X/"], "aa a+\n"), "X a+\n");
    assert_eq!(ok("sed", &["s/a\\{2\\}/X/"], "aaa\n"), "Xa\n");
    assert_eq!(ok("sed", &["s/a{2}/X/"], "aa a{2}\n"), "aa X\n");
    assert_eq!(ok("sed", &["-E", "s/a{2}/X/"], "aaa\n"), "Xa\n");
    assert_eq!(ok("sed", &["s/a|b/X/"], "ab a|b\n"), "ab X\n");
    assert_eq!(ok("sed", &["s/a\\|b/X/g"], "abc\n"), "XXc\n");
    assert_eq!(ok("sed", &["-E", "s/a|b/X/g"], "abc\n"), "XXc\n");
    assert_eq!(ok("sed", &["-r", "s/(a)(b)/\\2\\1/"], "ab\n"), "ba\n");
    assert_eq!(ok("sed", &["s/*a/X/"], "*a\n"), "X\n");
    assert_eq!(ok("sed", &["s/a^b/X/"], "a^b\n"), "X\n");
    assert_eq!(ok("sed", &["s/a$b/X/"], "a$b\n"), "X\n");
}

#[test]
fn backreferences_in_patterns() {
    assert_eq!(ok("sed", &["s/\\(a\\)\\1/X/"], "aab\n"), "Xb\n");
    assert_eq!(
        ok("sed", &["-E", "s/(.)\\1/<&>/g"], "aabbc\n"),
        "<aa><bb>c\n"
    );
    assert_eq!(sh("sed", &["s/a/\\1/"], Some("a\n")).1, 2, "no group 1");
}

#[test]
fn in_place_edits_files_and_keeps_backups() {
    let dir = tempfile::tempdir().expect("tempdir");
    let f = dir.path().join("f.txt");
    std::fs::write(&f, "one\ntwo\n").expect("write");
    let out = run_in(dir.path(), "sed", &["-i", "s/o/0/g", "f.txt"], None);
    assert_eq!((out.code, out.stdout.len()), (0, 0), "{}", out.stderr);
    assert_eq!(std::fs::read_to_string(&f).expect("read"), "0ne\ntw0\n");

    let out = run_in(dir.path(), "sed", &["-i.bak", "s/0/o/", "f.txt"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(std::fs::read_to_string(&f).expect("read"), "one\ntwo\n");
    let bak = dir.path().join("f.txt.bak");
    assert_eq!(std::fs::read_to_string(bak).expect("read"), "0ne\ntw0\n");

    let out = run_in(dir.path(), "sed", &["-ni", "-e", "1p", "f.txt"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(std::fs::read_to_string(&f).expect("read"), "one\n");

    let out = run_in(
        dir.path(),
        "sed",
        &["--in-place=old_*", "s/o/O/", "f.txt"],
        None,
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(std::fs::read_to_string(&f).expect("read"), "One\n");
    assert!(dir.path().join("old_f.txt").exists());
}

#[test]
fn in_place_handles_many_files_separately() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("a"), "x\nx\n").expect("write");
    std::fs::write(dir.path().join("b"), "x\nx\n").expect("write");
    let out = run_in(dir.path(), "sed", &["-i", "1d", "a", "b"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a")).expect("read"),
        "x\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b")).expect("read"),
        "x\n"
    );
}

#[test]
fn in_place_reports_missing_and_binary_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("bin"), [0xff, 0xfe, b'a']).expect("write");
    let out = run_in(dir.path(), "sed", &["-i", "s/a/b/", "missing"], None);
    assert_eq!(out.code, 4);
    assert!(out.stderr.contains("missing"), "{}", out.stderr);
    let out = run_in(dir.path(), "sed", &["-i", "s/a/b/", "bin"], None);
    assert_eq!(out.code, 4);
    assert_eq!(
        std::fs::read(dir.path().join("bin")).expect("read"),
        [0xff, 0xfe, b'a']
    );
}

#[test]
fn in_place_is_not_a_read_only_invocation() {
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(crate::is_read_only_invocation(
        "sed",
        &args(&["-n", "p", "f"])
    ));
    assert!(crate::is_read_only_invocation(
        "sed",
        &args(&["-E", "s/a/b/", "f"])
    ));
    for edit in [
        &["-i", "s/a/b/", "f"][..],
        &["-i.bak", "s/a/b/", "f"],
        &["-Ei", "s/a/b/", "f"],
        &["--in-place", "s/a/b/", "f"],
        &["--in-place=.bak", "s/a/b/", "f"],
    ] {
        assert!(
            !crate::is_read_only_invocation("sed", &args(edit)),
            "{edit:?}"
        );
    }
}
