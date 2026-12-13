use crate::test_util::{ok, sh};

#[test]
fn default_is_octal_words() {
    assert_eq!(ok("od", &[], "hi\n"), "0000000 064550 000012\n0000003\n");
    assert_eq!(ok("od", &[], ""), "0000000\n");
}

#[test]
fn hex_bytes_and_characters() {
    assert_eq!(
        ok("od", &["-t", "x1"], "hi\n"),
        "0000000 68 69 0a\n0000003\n"
    );
    assert_eq!(ok("od", &["-An", "-t", "x1"], "hi\n"), " 68 69 0a\n");
    assert_eq!(
        ok("od", &["-c"], "hi\n\t\0z\x7f"),
        "0000000   h   i  \\n  \\t  \\0   z 177\n0000007\n"
    );
    assert_eq!(
        ok("od", &["-a"], "hi\n\x20\x00\x7f"),
        "0000000   h   i  nl  sp nul del\n0000006\n"
    );
    assert_eq!(ok("od", &["-b"], "ab"), "0000000 141 142\n0000002\n");
}

#[test]
fn sizes_signs_and_partial_elements() {
    assert_eq!(
        ok("od", &["-t", "d1"], "\u{7f}\x01"),
        "0000000  127    1\n0000002\n"
    );
    assert_eq!(
        ok("od", &["-t", "u2"], "\x01\x02\x03"),
        "0000000   513     3\n0000003\n"
    );
    assert_eq!(
        ok("od", &["-t", "x4"], "\x01\x02\x03\x04"),
        "0000000 04030201\n0000004\n"
    );
    assert_eq!(
        ok("od", &["-t", "xS"], "\x01\x02"),
        "0000000 0201\n0000002\n"
    );
    assert_eq!(ok("od", &["-x"], "ab"), "0000000 6261\n0000002\n");
}

#[test]
fn address_radix_skip_count_and_width() {
    assert_eq!(
        ok("od", &["-A", "x", "-t", "x1", "-j", "1", "-N", "2"], "abcd"),
        "000001 62 63\n000003\n"
    );
    assert_eq!(
        ok("od", &["-A", "d", "-t", "x1", "-w", "2"], "abcd"),
        "0000000 61 62\n0000002 63 64\n0000004\n"
    );
}

#[test]
fn duplicate_lines_squeeze_unless_verbose() {
    let input = "a".repeat(48);
    let out = ok("od", &["-t", "x1"], &input);
    assert_eq!(
        out,
        "0000000 61 61 61 61 61 61 61 61 61 61 61 61 61 61 61 61\n*\n0000060\n"
    );
    let out = ok("od", &["-v", "-t", "x1"], &input);
    assert_eq!(out.lines().count(), 4);
}

#[test]
fn several_types_print_one_line_each() {
    assert_eq!(
        ok("od", &["-t", "x1", "-t", "c"], "ab"),
        "0000000 61 62\n          a   b\n0000002\n"
    );
}

#[test]
fn unsupported_things_are_errors() {
    assert_eq!(sh("od", &["-f"], Some("a")).1, 2);
    assert_eq!(sh("od", &["-t", "f4"], Some("a")).1, 2);
    assert_eq!(sh("od", &["-t", "x3"], Some("a")).1, 2);
    assert_eq!(sh("od", &["-A", "q"], Some("a")).1, 2);
    assert_eq!(sh("od", &["-w", "3", "-t", "x2"], Some("a")).1, 2);
}

#[test]
fn reads_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("f"), "AB").expect("write");
    let out = crate::test_util::run_in(dir.path(), "od", &["-t", "x1", "f"], None);
    assert_eq!(out.stdout_lossy(), "0000000 41 42\n0000002\n");
}
