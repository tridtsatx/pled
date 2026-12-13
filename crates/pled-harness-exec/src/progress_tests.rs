use super::*;

#[test]
fn cargo_test_progress_flow() {
    let mut parser = ProgressParser::new();

    let p1 = parser.feed_line("running 3 tests", 100);
    assert!(p1.is_some());
    let p1 = p1.unwrap();
    assert_eq!(p1.current, Some(0));
    assert_eq!(p1.total, Some(3));
    assert_eq!(p1.percent, Some(0.0));

    let p2 = parser.feed_line("test tests::test_one ... ok", 101);
    assert!(p2.is_some());
    let p2 = p2.unwrap();
    assert_eq!(p2.current, Some(1));
    assert_eq!(p2.total, Some(3));
    assert_eq!(p2.message.as_deref(), Some("tests::test_one"));

    let p3 = parser.feed_line("test tests::test_two ... ok", 102);
    assert!(p3.is_some());
    let p3 = p3.unwrap();
    assert_eq!(p3.current, Some(2));
    assert_eq!(p3.total, Some(3));
    assert_eq!(p3.message.as_deref(), Some("tests::test_two"));

    let p4 = parser.feed_line(
        "test result: ok. 2 passed; 0 failed; 0 ignored; finished in 0.01s",
        103,
    );
    assert!(p4.is_some());
    let p4 = p4.unwrap();
    assert_eq!(p4.current, Some(3));
    assert_eq!(p4.total, Some(3));
    assert_eq!(p4.percent, Some(100.0));

    assert_eq!(parser.last(), Some(&p4));
}

#[test]
fn cargo_build_and_warnings_errors() {
    let mut parser = ProgressParser::new();

    let p = parser.feed_line("   Compiling pled-harness-exec v0.1.0 (/path)", 100);
    assert!(p.is_some());
    let p = p.unwrap();
    assert_eq!(p.current, None);
    assert_eq!(p.total, None);
    assert_eq!(p.message.as_deref(), Some("Compiling pled-harness-exec"));

    let _ = parser.feed_line("warning: unused variable `x`", 101);
    assert_eq!(parser.warnings(), 1);

    let _ = parser.feed_line("error[E0425]: cannot find value `y` in this scope", 102);
    assert_eq!(parser.errors(), 1);

    let _ = parser.feed_line("warning[dead_code]: struct `Foo` is never constructed", 103);
    assert_eq!(parser.warnings(), 2);
}

#[test]
fn eslint_problems_summary() {
    let mut parser = ProgressParser::new();
    let _ = parser.feed_line("✖ 3 problems (2 errors, 1 warning)", 100);
    assert_eq!(parser.errors(), 2);
    assert_eq!(parser.warnings(), 1);
}

#[test]
fn jest_tests_line() {
    let mut parser = ProgressParser::new();
    let p = parser.feed_line("Tests: 3 failed, 200 passed, 203 total", 100);
    assert!(p.is_some());
    let p = p.unwrap();
    assert_eq!(p.current, Some(203));
    assert_eq!(p.total, Some(203));
    assert_eq!(p.percent, Some(100.0));
}

#[test]
fn pytest_progress() {
    let mut parser = ProgressParser::new();
    let p1 = parser.feed_line("collected 50 items", 100);
    assert!(p1.is_some());
    let p1 = p1.unwrap();
    assert_eq!(p1.total, Some(50));
    assert_eq!(p1.current, Some(0));

    let p2 = parser.feed_line("tests/test_foo.py ....   [ 45%]", 101);
    assert!(p2.is_some());
    let p2 = p2.unwrap();
    assert_eq!(p2.percent, Some(45.0));
    assert_eq!(p2.total, Some(50));
}

#[test]
fn generic_ratio_and_percent() {
    let mut parser = ProgressParser::new();
    let p1 = parser.feed_line("Downloaded 5 / 20", 100);
    assert!(p1.is_some());
    let p1 = p1.unwrap();
    assert_eq!(p1.current, Some(5));
    assert_eq!(p1.total, Some(20));
    assert_eq!(p1.percent, Some(25.0));

    let p2 = parser.feed_line("Building packages 80%", 101);
    assert!(p2.is_some());
    let p2 = p2.unwrap();
    assert_eq!(p2.percent, Some(80.0));
}

#[test]
fn ansi_escape_stripping() {
    let mut parser = ProgressParser::new();
    let p = parser.feed_line("\x1b[32mrunning 5 tests\x1b[0m", 100);
    assert!(p.is_some());
    let p = p.unwrap();
    assert_eq!(p.total, Some(5));
}

/// The literal guards must not change what matches: near-miss lines (the
/// guard word without the pattern) count nothing, real ones still count.
#[test]
fn literal_guards_keep_the_patterns_exact() {
    let mut parser = ProgressParser::new();
    for line in [
        "12345",
        "an error occurred",
        "warnings are fine",
        "a/b/c path",
        "100% sure, not at the end",
        "running late",
        "test me",
    ] {
        assert!(parser.feed_line(line, 1).is_none(), "{line}");
    }
    assert_eq!((parser.warnings(), parser.errors()), (0, 0));

    let _ = parser.feed_line("\x1b[33mwarning\x1b[0m: unused", 2);
    let _ = parser.feed_line("error[E0425]: nope", 3);
    assert_eq!((parser.warnings(), parser.errors()), (1, 1));
    let _ = parser.feed_line("✖ 4 problems (3 errors, 1 warning)", 4);
    assert_eq!((parser.warnings(), parser.errors()), (1, 3));
    let p = parser
        .feed_line("   Compiling serde v1.0", 5)
        .expect("compiling");
    assert_eq!(p.message.as_deref(), Some("Compiling serde"));
    let p = parser.feed_line("step 3/7", 6).expect("ratio");
    assert_eq!((p.current, p.total), (Some(3), Some(7)));
}

#[test]
fn unchanged_line_returns_none() {
    let mut parser = ProgressParser::new();
    let _ = parser.feed_line("Building packages 80%", 100);
    let p2 = parser.feed_line("Building packages 80%", 101);
    assert!(p2.is_none());
}

/// Each tool's own line, fed the way the supervisor does: one progress value
/// per changed percent, none for the repeats.
#[test]
fn transfer_tool_lines_become_percent_progress() {
    let lines = [
        "  1,234,567,890  45%   12.34MB/s    0:01:23 (xfr#3, to-chk=10/50)",
        " 45 35.0G   45 15.7G    0     0  42.1M      0  0:14:12  0:06:23  0:07:49 41.9M",
        "45%[=====>           ] 12.3M  1.2MB/s    eta 3s",
        "1.20GiB 0:00:10 [ 120MiB/s] [=====>      ] 45% ETA 0:00:12",
        "######################                                  45.2%",
    ];
    for (ix, line) in lines.iter().enumerate() {
        let mut parser = ProgressParser::new();
        let progress = parser
            .feed_line(line, 7)
            .unwrap_or_else(|| panic!("line {ix} not parsed: {line}"));
        let percent = progress.percent.expect("percent");
        assert!((45.0..46.0).contains(&percent), "line {ix}: {percent}");
        assert_eq!(progress.source, ProgressSource::Parsed);
        assert_eq!(
            parser.feed_line(line, 8),
            None,
            "an unchanged percent is no news"
        );
    }
}

#[test]
fn a_finished_transfer_reaches_one_hundred() {
    let mut parser = ProgressParser::new();
    parser.feed_line("  1.2G  99%  12.3MB/s  0:00:01", 1);
    let done = parser.feed_line("  1.2G 100%  12.3MB/s  0:01:10 (xfr#1, to-chk=0/1)", 2);
    assert_eq!(done.and_then(|p| p.percent), Some(100.0));
}
