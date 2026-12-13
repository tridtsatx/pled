use crate::test_util::{ok, run_in, sh};

#[test]
fn batches_words_like_xargs() {
    assert_eq!(ok("xargs", &[], "a b\nc\n"), "a b c\n");
    assert_eq!(ok("xargs", &["-n", "2"], "a b c\n"), "a b\nc\n");
    assert_eq!(ok("xargs", &["-n1", "echo", "x"], "a b\n"), "x a\nx b\n");
    assert_eq!(
        ok("xargs", &["echo"], "'a b' \"c d\" e\\ f\n"),
        "a b c d e f\n"
    );
}

#[test]
fn empty_input_runs_once_unless_r() {
    assert_eq!(ok("xargs", &["echo", "x"], ""), "x\n");
    assert_eq!(ok("xargs", &["-r", "echo", "x"], ""), "");
}

#[test]
fn replace_string_runs_once_per_line() {
    assert_eq!(
        ok("xargs", &["-I", "{}", "echo", "<{}>"], "a b\n c\n\nd\n"),
        "<a b>\n<c>\n<d>\n"
    );
    assert_eq!(ok("xargs", &["-I{}", "echo", "{}-{}"], "x\n"), "x-x\n");
    assert_eq!(ok("xargs", &["-I", "{}", "echo", "{}"], ""), "");
    assert_eq!(
        ok("xargs", &["-I", "%", "echo", "'%'"], "'a b'\n"),
        "'a b'\n"
    );
}

#[test]
fn max_lines_groups_input_lines() {
    assert_eq!(ok("xargs", &["-L", "1", "echo"], "a b\nc\n"), "a b\nc\n");
    assert_eq!(ok("xargs", &["-L2", "echo"], "a\nb\nc\n"), "a b\nc\n");
    assert_eq!(sh("xargs", &["-L", "0", "echo"], Some("a\n")).1, 2);
}

#[test]
fn delimiter_and_null_split_without_quote_processing() {
    assert_eq!(
        ok("xargs", &["-d", "\\n", "echo"], "a b\n'c'\n"),
        "a b 'c'\n"
    );
    assert_eq!(
        ok("xargs", &["-d", ",", "-n1", "echo"], "a,b c,d"),
        "a\nb c\nd\n"
    );
    assert_eq!(ok("xargs", &["-0", "-n1", "echo"], "a b\0c\0"), "a b\nc\n");
    assert_eq!(
        ok("xargs", &["-d", "\\t", "-n1", "echo"], "a\tb\n"),
        "a\nb\n\n"
    );
    assert_eq!(sh("xargs", &["-d", "ab", "echo"], Some("")).1, 2);
    assert_eq!(sh("xargs", &["-0", "-d", ",", "echo"], Some("")).1, 2);
}

#[test]
fn verbose_prints_each_command_to_stderr() {
    let out = run_in(
        std::path::Path::new("."),
        "xargs",
        &["-t", "-n1", "echo", "x"],
        Some("a b\n"),
    );
    assert_eq!(out.stderr, "echo x a\necho x b\n");
    assert_eq!(out.stdout_lossy(), "x a\nx b\n");
}

#[test]
fn failures_continue_and_exit_123() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("ok"), "fine\n").expect("write");
    let out = run_in(dir.path(), "xargs", &["-n1", "cat"], Some("missing ok\n"));
    assert_eq!(out.code, 123);
    assert_eq!(out.stdout_lossy(), "fine\n");
    assert!(out.stderr.contains("missing"), "{}", out.stderr);
}

#[test]
fn rejects_foreign_commands_and_bad_options() {
    assert_eq!(sh("xargs", &["git", "status"], Some("")).1, 2);
    assert_eq!(sh("xargs", &["-s", "10", "echo"], Some("")).1, 2);
    assert_eq!(sh("xargs", &["echo"], None).1, 2);
    assert_eq!(sh("xargs", &["echo"], Some("'a\n")).1, 2);
}

#[test]
fn options_end_at_the_command() {
    let plan = super::plan(&words(&["-n", "1", "grep", "-n", "x"]), Some(b"a b")).unwrap();
    assert_eq!(plan.command, "grep");
    assert_eq!(
        plan.runs,
        vec![words(&["-n", "x", "a"]), words(&["-n", "x", "b"])]
    );
    let plan = super::plan(&words(&["-r", "--", "-x"]), Some(b"")).unwrap();
    assert_eq!(plan.command, "-x");
    assert!(plan.runs.is_empty());
    let plan = super::plan(&words(&["-I{}", "echo", "-I", "{}"]), Some(b"a\n")).unwrap();
    assert_eq!(plan.runs, vec![words(&["-I", "a"])]);
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}
