use crate::test_util::{ok, sh};

#[test]
fn echo_joins_arguments() {
    assert_eq!(ok("echo", &["a", "b"], ""), "a b\n");
    assert_eq!(ok("echo", &[], ""), "\n");
    assert_eq!(ok("echo", &["-n", "a"], ""), "a");
    assert_eq!(ok("echo", &["a", "-n"], ""), "a -n\n");
}

#[test]
fn echo_expands_escapes_only_with_e() {
    assert_eq!(ok("echo", &["-e", "a\\nb"], ""), "a\nb\n");
    assert_eq!(ok("echo", &["a\\nb"], ""), "a\\nb\n");
    assert_eq!(ok("echo", &["-E", "-e", "a\\tb"], ""), "a\\tb\n");
    assert_eq!(ok("echo", &["-e", "\\x41\\101"], ""), "AA\n");
}

#[test]
fn printf_formats() {
    assert_eq!(ok("printf", &["%s-%s\\n", "a", "b"], ""), "a-b\n");
    assert_eq!(ok("printf", &["%d\\n", "42"], ""), "42\n");
    assert_eq!(ok("printf", &["%05d\\n", "42"], ""), "00042\n");
    assert_eq!(
        ok("printf", &["%x %X %o\\n", "255", "255", "8"], ""),
        "ff FF 10\n"
    );
    assert_eq!(ok("printf", &["%6.2f\\n", "3.14159"], ""), "  3.14\n");
    assert_eq!(ok("printf", &["%-5s|\\n", "ab"], ""), "ab   |\n");
    assert_eq!(ok("printf", &["%c\\n", "xyz"], ""), "x\n");
}

#[test]
fn printf_reuses_the_format() {
    assert_eq!(ok("printf", &["%s\\n", "a", "b", "c"], ""), "a\nb\nc\n");
    assert_eq!(ok("printf", &["%s %s\\n", "a", "b", "c"], ""), "a b\nc \n");
    assert_eq!(ok("printf", &["100%%\\n"], ""), "100%\n");
}

#[test]
fn printf_escapes_without_args() {
    assert_eq!(ok("printf", &["a\\tb\\n"], ""), "a\tb\n");
}

#[test]
fn printf_rejects_bad_usage() {
    assert_eq!(sh("printf", &[], None).1, 2);
    assert_eq!(sh("printf", &["%Z"], Some("")).1, 2);
    assert_eq!(sh("printf", &["%"], Some("")).1, 2);
}

#[test]
fn printf_non_numeric_argument_is_an_error_like_bash() {
    let out = crate::run(
        "printf",
        &["%d\n".into(), "x".into()],
        None,
        std::path::Path::new("."),
    );
    assert_eq!(out.stdout_lossy(), "0\n");
    assert_eq!(out.stderr, "printf: x: invalid number\n");
    assert_eq!(out.code, 1);
    let out = crate::run(
        "printf",
        &["%d %d\n".into(), "12abc".into(), "7".into()],
        None,
        std::path::Path::new("."),
    );
    assert_eq!(out.stdout_lossy(), "12 7\n");
    assert_eq!(out.stderr, "printf: 12abc: invalid number\n");
    assert_eq!(out.code, 1);
    let out = crate::run(
        "printf",
        &["%f\n".into(), "y".into()],
        None,
        std::path::Path::new("."),
    );
    assert_eq!((out.stdout_lossy().as_str(), out.code), ("0\n", 1));
    assert_eq!(sh("printf", &["%d\n", "1.5"], None).1, 1);
}

#[test]
fn printf_numeric_forms_stay_silent() {
    assert_eq!(
        sh("printf", &["%d\n", "0x1f"], None),
        ("31\n".to_string(), 0)
    );
    assert_eq!(sh("printf", &["%d\n", "010"], None), ("8\n".to_string(), 0));
    assert_eq!(sh("printf", &["%d\n", "-5"], None), ("-5\n".to_string(), 0));
    assert_eq!(sh("printf", &["%d\n", "'A"], None), ("65\n".to_string(), 0));
    assert_eq!(sh("printf", &["%d\n", ""], None), ("0\n".to_string(), 0));
    assert_eq!(sh("printf", &["%s\n", "x"], None), ("x\n".to_string(), 0));
    assert_eq!(sh("printf", &["%.1f\n", "2.55"], None).1, 0);
}
