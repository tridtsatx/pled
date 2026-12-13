use super::*;

#[test]
fn parses_vitest_with_expected_received_and_ansi() {
    let raw = "\
 \x1b[32m✓\x1b[0m meter.test.ts (14 tests) 212ms
 \x1b[32m✓\x1b[0m palette.test.ts (15 tests) 340ms
 \x1b[33m❯\x1b[0m session-list.test.ts (9 tests | 1 failed | 2 skipped) 96ms
   ✓ groups sessions by project 4ms
   × sorts waiting sessions first 12ms
     → expected [ 's2', 's3', 's1' ] to deeply equal [ 's3', 's2', 's1' ]
   ↓ hides archived [skipped]

⎯⎯⎯⎯⎯⎯⎯ Failed Tests 1 ⎯⎯⎯⎯⎯⎯⎯

 FAIL  session-list.test.ts > sorts waiting sessions first
AssertionError: expected [ 's2', 's3', 's1' ] to deeply equal [ 's3', 's2', 's1' ]
 ❯ web/src/session-list.test.ts:48:34

 Test Files  1 failed | 2 passed (3)
      Tests  1 failed | 37 passed | 2 skipped (40)
   Duration  1.92s
";

    let clean = crate::transcript::tools::ansi::strip_ansi(raw);
    let view = parse_js_tests("pnpm --dir web test", &clean).expect("parses vitest");
    assert_eq!(view.runner, "vitest");
    assert_eq!(view.passed, 37);
    assert_eq!(view.failed, 1);
    assert_eq!(view.ignored, 2);
    assert_eq!(view.duration.as_deref(), Some("1.92s"));
    assert!(!view.truncated);
    assert_eq!(view.groups.len(), 3);
    assert_eq!(view.failures.len(), 1);
    let fail = &view.failures[0];
    assert_eq!(
        fail.name,
        "session-list.test.ts > sorts waiting sessions first"
    );
    assert_eq!(
        fail.location.as_deref(),
        Some("web/src/session-list.test.ts:48:34")
    );
    assert_eq!(fail.expected.as_deref(), Some("[ 's3', 's2', 's1' ]"));
    assert_eq!(fail.received.as_deref(), Some("[ 's2', 's3', 's1' ]"));
}

#[test]
fn parses_jest_output_and_truncated_vitest() {
    let jest = "\
PASS src/utils.test.ts
FAIL src/session.test.ts
  ● session list › sorts waiting sessions first

    expect(received).toEqual(expected)

    Expected: [\"s3\", \"s2\", \"s1\"]
    Received: [\"s2\", \"s3\", \"s1\"]

      at Object.<anonymous> (src/session.test.ts:48:25)

Test Suites: 1 failed, 1 passed, 2 total
Tests:       1 failed, 11 passed, 12 total
Time:        1.42 s
";
    let view = parse_js_tests("npx jest", jest).expect("parses jest");
    assert_eq!(view.runner, "jest");
    assert_eq!(view.passed, 11);
    assert_eq!(view.failed, 1);
    assert_eq!(view.duration.as_deref(), Some("1.42s"));
    assert!(!view.truncated);
    assert_eq!(view.failures.len(), 1);
    assert_eq!(
        view.failures[0].expected.as_deref(),
        Some("[\"s3\", \"s2\", \"s1\"]")
    );
    assert_eq!(
        view.failures[0].received.as_deref(),
        Some("[\"s2\", \"s3\", \"s1\"]")
    );
    assert_eq!(
        view.failures[0].location.as_deref(),
        Some("src/session.test.ts:48:25")
    );

    let trunc = "\
 ✓ meter.test.ts (14 tests) 212ms
 ❯ session-list.test.ts (9 tests | 1 failed) 96ms
   × sorts waiting sessions first
     → expected [1] to deeply equal [2]";
    let view_trunc = parse_js_tests("vitest run", trunc).expect("parses truncated vitest");
    assert!(view_trunc.truncated);
    assert_eq!(view_trunc.failed, 1);
    assert_eq!(view_trunc.failures.len(), 1);
    assert_eq!(view_trunc.failures[0].expected.as_deref(), Some("[2]"));
    assert_eq!(view_trunc.failures[0].received.as_deref(), Some("[1]"));
}
