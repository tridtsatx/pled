use super::*;

#[test]
fn parses_cargo_test_with_ansi_failures_and_assertions() {
    let raw = "\
\x1b[1;32m   Compiling\x1b[0m pled-harness-gui v1.1.0 (/work/codeapp/crates/pled-harness-gui)
\x1b[1;32m    Finished\x1b[0m `test` profile [unoptimized + debuginfo] target(s) in 1.24s
\x1b[1;32m     Running\x1b[0m unittests src/lib.rs (target/debug/deps/pled_harness_gui-abc)

running 3 tests
test theme::tests::dark_tokens ... \x1b[32mok\x1b[0m
test theme::tests::light_accent ... \x1b[31mFAILED\x1b[0m
test theme::tests::future_mode ... \x1b[33mignored\x1b[0m

failures:

---- theme::tests::light_accent stdout ----

thread 'theme::tests::light_accent' panicked at crates/pled-harness-gui/src/theme_tests.rs:28:5:
assertion `left == right` failed
  left: \"#e3a857\"
 right: \"#93590a\"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    theme::tests::light_accent

test result: \x1b[31mFAILED\x1b[0m. 1 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
";

    let clean = crate::transcript::tools::ansi::strip_ansi(raw);
    let view = parse_cargo_test(&clean).expect("parses cargo test");
    assert_eq!(view.runner, "cargo test");
    assert_eq!(view.passed, 1);
    assert_eq!(view.failed, 1);
    assert_eq!(view.ignored, 1);
    assert_eq!(view.duration.as_deref(), Some("0.41s"));
    assert!(!view.truncated);

    assert_eq!(view.failures.len(), 1);
    let fail = &view.failures[0];
    assert_eq!(fail.name, "theme::tests::light_accent");
    assert_eq!(
        fail.location.as_deref(),
        Some("crates/pled-harness-gui/src/theme_tests.rs:28:5")
    );
    assert_eq!(fail.received.as_deref(), Some("\"#e3a857\""));
    assert_eq!(fail.expected.as_deref(), Some("\"#93590a\""));
    assert!(
        fail.message
            .iter()
            .any(|m| m.contains("assertion `left == right` failed"))
    );
}

#[test]
fn parses_cargo_nextest_with_failures_and_summary() {
    let output = "\
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.80s
    Starting 3 tests across 1 binary
        PASS [   0.005s] pled-harness-gui::lib theme_tests::dark
        FAIL [   0.012s] pled-harness-gui::lib theme_tests::contrast
  stdout ───
  stderr ───

thread 'theme_tests::contrast' panicked at crates/pled-harness-gui/src/theme_tests.rs:50:9:
contrast too low
  left: 3.1
 right: 4.5
        SKIP [   0.000s] pled-harness-gui::lib theme_tests::slow
------------
     Summary [   0.020s] 3 tests run: 1 passed, 1 failed, 1 skipped
        FAIL [   0.012s] pled-harness-gui::lib theme_tests::contrast
";

    let view = parse_cargo_test(output).expect("parses nextest");
    assert_eq!(view.runner, "cargo nextest");
    assert_eq!(view.passed, 1);
    assert_eq!(view.failed, 1);
    assert_eq!(view.ignored, 1);
    assert_eq!(view.duration.as_deref(), Some("0.020s"));
    assert!(!view.truncated);
    assert_eq!(view.failures.len(), 1);
    assert_eq!(view.failures[0].name, "theme_tests::contrast");
    assert_eq!(view.failures[0].received.as_deref(), Some("3.1"));
    assert_eq!(view.failures[0].expected.as_deref(), Some("4.5"));
}

#[test]
fn parses_truncated_cargo_test_before_summary() {
    let truncated = "\
running 4 tests
test alpha ... ok
test beta ... ok
test gamma ... FAILED

failures:

---- gamma stdout ----
thread 'gamma' panicked at src/lib.rs:12:5:
unexpected nil";

    let view = parse_cargo_test(truncated).expect("parses truncated output");
    assert!(view.truncated);
    assert_eq!(view.passed, 2);
    assert_eq!(view.failed, 1);
    assert_eq!(view.failures.len(), 1);
    assert_eq!(view.failures[0].name, "gamma");
    assert_eq!(
        view.failures[0].location.as_deref(),
        Some("src/lib.rs:12:5")
    );
}
