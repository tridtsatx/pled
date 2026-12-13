use super::*;

#[test]
fn parses_pytest_verbose_failures_with_ansi_and_assertions() {
    let raw = "\
\x1b[1m============================= test session starts ==============================\x1b[0m
collected 3 items

tests/rules/test_python_pack.py::test_imports \x1b[32mPASSED\x1b[0m                   [ 33%]
tests/rules/test_python_pack.py::test_rule_severity \x1b[31mFAILED\x1b[0m             [ 66%]
tests/rules/test_python_pack.py::test_legacy \x1b[33mSKIPPED\x1b[0m (deprecated)      [100%]

=================================== FAILURES ===================================
_____________________________ test_rule_severity ______________________________

    def test_rule_severity():
>       assert result.severity == \"error\"
\x1b[1;31mE       AssertionError: assert 'warning' == 'error'\x1b[0m
E         - error
E         + warning

tests/rules/test_python_pack.py:42: AssertionError
=========================== short test summary info ============================
FAILED tests/rules/test_python_pack.py::test_rule_severity - AssertionError: assert 'warning' == 'error'
================== \x1b[31m1 failed\x1b[0m, \x1b[32m1 passed\x1b[0m, \x1b[33m1 skipped\x1b[0m in 0.14s ==================
";

    let clean = crate::transcript::tools::ansi::strip_ansi(raw);
    let view = parse_pytest(&clean).expect("parses pytest");
    assert_eq!(view.runner, "pytest");
    assert_eq!(view.passed, 1);
    assert_eq!(view.failed, 1);
    assert_eq!(view.ignored, 1);
    assert_eq!(view.duration.as_deref(), Some("0.14s"));
    assert!(!view.truncated);
    assert_eq!(view.groups.len(), 1);
    assert_eq!(view.groups[0].name, "tests/rules/test_python_pack.py");
    assert_eq!(view.failures.len(), 1);
    let fail = &view.failures[0];
    assert_eq!(
        fail.name,
        "tests/rules/test_python_pack.py::test_rule_severity"
    );
    assert_eq!(
        fail.location.as_deref(),
        Some("tests/rules/test_python_pack.py:42")
    );
    assert_eq!(fail.received.as_deref(), Some("'warning'"));
    assert_eq!(fail.expected.as_deref(), Some("'error'"));
}

#[test]
fn parses_pytest_quiet_and_truncated_dot_progress() {
    let quiet = "\
........................                                                 [100%]
24 passed in 0.61s
";
    let view = parse_pytest(quiet).expect("parses quiet pytest");
    assert_eq!(view.passed, 24);
    assert_eq!(view.failed, 0);
    assert_eq!(view.duration.as_deref(), Some("0.61s"));
    assert!(!view.truncated);

    let truncated = "\
..Fs.                                                                    [ 50%]
=================================== FAILURES ===================================
_____________________________ test_broken ______________________________
>       assert actual == 10
E       AssertionError: assert 5 == 10";
    let view_trunc = parse_pytest(truncated).expect("parses truncated pytest");
    assert!(view_trunc.truncated);
    assert_eq!(view_trunc.passed, 3);
    assert_eq!(view_trunc.failed, 1);
    assert_eq!(view_trunc.ignored, 1);
    assert_eq!(view_trunc.failures.len(), 1);
    assert_eq!(view_trunc.failures[0].received.as_deref(), Some("5"));
    assert_eq!(view_trunc.failures[0].expected.as_deref(), Some("10"));
}
