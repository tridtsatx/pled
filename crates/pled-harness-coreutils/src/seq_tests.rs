use crate::test_util::{ok, sh};

#[test]
fn counts_up_and_down() {
    assert_eq!(ok("seq", &["3"], ""), "1\n2\n3\n");
    assert_eq!(ok("seq", &["2", "4"], ""), "2\n3\n4\n");
    assert_eq!(ok("seq", &["1", "2", "7"], ""), "1\n3\n5\n7\n");
    assert_eq!(ok("seq", &["3", "-1", "1"], ""), "3\n2\n1\n");
    assert_eq!(ok("seq", &["-2", "0"], ""), "-2\n-1\n0\n");
    assert_eq!(ok("seq", &["0"], ""), "");
    assert_eq!(ok("seq", &["5", "1"], ""), "");
}

#[test]
fn decimals_keep_their_places() {
    assert_eq!(
        ok("seq", &["0", "0.5", "2"], ""),
        "0.0\n0.5\n1.0\n1.5\n2.0\n"
    );
    assert_eq!(ok("seq", &["1", "0.1", "1.3"], ""), "1.0\n1.1\n1.2\n1.3\n");
    assert_eq!(ok("seq", &["1.5", "3"], ""), "1.5\n2.5\n");
}

#[test]
fn separator_width_and_format() {
    assert_eq!(ok("seq", &["-s", ",", "3"], ""), "1,2,3\n");
    assert_eq!(ok("seq", &["-s", "", "3"], ""), "123\n");
    assert_eq!(ok("seq", &["-w", "8", "11"], ""), "08\n09\n10\n11\n");
    assert_eq!(ok("seq", &["-w", "-2", "1"], ""), "-2\n-1\n00\n01\n");
    assert_eq!(ok("seq", &["-f", "%.2f", "2"], ""), "1.00\n2.00\n");
    assert_eq!(ok("seq", &["-f", "n%g", "2"], ""), "n1\nn2\n");
    assert_eq!(sh("seq", &["-w", "-f", "%g", "3"], None).1, 2);
}

#[test]
fn bad_operands_exit_two() {
    assert_eq!(sh("seq", &[], None).1, 2);
    assert_eq!(sh("seq", &["x"], None).1, 2);
    assert_eq!(sh("seq", &["1", "0", "3"], None).1, 2);
    assert_eq!(sh("seq", &["1", "2", "3", "4"], None).1, 2);
    assert_eq!(sh("seq", &["-q", "3"], None).1, 2);
}

#[test]
fn huge_ranges_are_capped() {
    let out = crate::run(
        "seq",
        &["1".to_string(), "999999999999".to_string()],
        None,
        std::path::Path::new("."),
    );
    assert_eq!(out.code, 0);
    assert!(out.stdout.len() >= crate::MAX_OUTPUT_BYTES);
    assert!(out.stderr.contains("output limited"), "{}", out.stderr);
}
