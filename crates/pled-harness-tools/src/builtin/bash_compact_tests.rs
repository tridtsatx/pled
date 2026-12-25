use super::compact_shell_output;

fn lines(prefix: &str, n: usize, suffix: &str) -> String {
    (0..n)
        .map(|i| format!("{prefix}{i}{suffix}\n"))
        .collect::<String>()
}

#[test]
fn short_clean_output_is_unchanged() {
    let raw = "hello\nworld\n[exit code 0]";
    assert_eq!(compact_shell_output(raw), raw);
}

#[test]
fn strips_ansi_and_progress_redraws() {
    let raw = "\u{1b}[32mok\u{1b}[0m\n 10%\r 50%\r100%\ndone\n";
    assert_eq!(compact_shell_output(raw), "ok\n100%\ndone\n");
}

#[test]
fn trims_trailing_whitespace_and_keeps_leading() {
    assert_eq!(compact_shell_output("  a  \t\nb \n"), "  a\nb\n");
}

#[test]
fn collapses_blank_line_runs() {
    assert_eq!(compact_shell_output("a\n\n\n\n\nb\n"), "a\n\nb\n");
    assert_eq!(compact_shell_output("a\n   \n\t\nb"), "a\n\nb");
}

#[test]
fn collapses_identical_runs_of_five_or_more() {
    let raw = format!("{}end\n", "same\n".repeat(7));
    assert_eq!(
        compact_shell_output(&raw),
        "same\n[... repeated 6 more times ...]\nend\n"
    );
}

#[test]
fn keeps_four_identical_lines() {
    let raw = "x\nx\nx\nx\ny\n";
    assert_eq!(compact_shell_output(raw), raw);
}

#[test]
fn identical_blank_lines_are_not_a_repeat_marker() {
    let raw = format!("a{}b\n", "\n".repeat(10));
    assert_eq!(compact_shell_output(&raw), "a\n\nb\n");
}

#[test]
fn collapses_build_progress_in_long_output() {
    let mut raw = lines("   Compiling crate", 45, " v1.0.0");
    raw.push_str("error[E0432]: unresolved import\n --> src/lib.rs:1:5\n");
    raw.push_str("error: could not compile `app`\n");
    let out = compact_shell_output(&raw);
    assert!(
        out.contains("[... 45 build/install lines omitted ...]"),
        "{out}"
    );
    assert!(!out.contains("Compiling crate3 "));
    assert!(out.contains("error[E0432]: unresolved import"));
    assert!(out.contains("could not compile `app`"));
}

#[test]
fn progress_collapse_needs_long_output_and_long_run() {
    let short = lines("Compiling c", 10, "");
    assert_eq!(compact_shell_output(&short), short);

    let mut raw = lines("Compiling c", 5, "");
    raw.push_str(&lines("other line ", 40, ""));
    let out = compact_shell_output(&raw);
    assert!(out.contains("Compiling c4"), "run of 5 stays: {out}");
    assert!(!out.contains("build/install lines omitted"));
}

#[test]
fn progress_lines_with_diagnostics_or_finished_are_kept() {
    let mut raw = lines("Compiling c", 10, "");
    raw.push_str("Compiling thiserror v1.0.0\n");
    raw.push_str("Compiling bad v1.0.0 warning: unused\n");
    raw.push_str("Checking x failed\n");
    raw.push_str("Compiling y panicked\n");
    raw.push_str("Finished `dev` profile in 3s\n");
    raw.push_str(&lines("pad ", 30, ""));
    let out = compact_shell_output(&raw);
    assert!(
        out.contains("[... 11 build/install lines omitted ...]"),
        "{out}"
    );
    assert!(out.contains("Compiling bad v1.0.0 warning: unused"));
    assert!(out.contains("Checking x failed"));
    assert!(out.contains("Compiling y panicked"));
    assert!(out.contains("Finished `dev` profile in 3s"));
}

#[test]
fn collapses_passing_tests_keeping_edges() {
    let mut raw = String::from("running 40 tests\n");
    raw.push_str(&lines("test mod::t", 40, " ... ok"));
    raw.push_str("\ntest result: ok. 40 passed; 0 failed; 0 ignored\n");
    let out = compact_shell_output(&raw);
    assert!(
        out.contains("test mod::t0 ... ok\ntest mod::t1 ... ok\n"),
        "{out}"
    );
    assert!(out.contains("[... 36 passing tests omitted ...]"));
    assert!(out.contains("test mod::t38 ... ok\ntest mod::t39 ... ok\n"));
    assert!(!out.contains("test mod::t20 "));
    assert!(out.contains("test result: ok. 40 passed"));
    assert!(out.contains("running 40 tests"));
}

#[test]
fn failing_and_ignored_tests_split_the_pass_run_and_survive() {
    let mut raw = lines("test a::t", 20, " ... ok");
    raw.push_str("test a::broken ... FAILED\n");
    raw.push_str("test a::skipped ... ignored\n");
    raw.push_str(&lines("test b::t", 20, " ... ok"));
    raw.push_str("failures:\n    a::broken\n");
    let out = compact_shell_output(&raw);
    assert!(out.contains("test a::broken ... FAILED"));
    assert!(out.contains("test a::skipped ... ignored"));
    assert!(out.contains("[... 16 passing tests omitted ...]"));
    assert_eq!(out.matches("passing tests omitted").count(), 2);
    assert!(out.contains("failures:"));
}

#[test]
fn passing_names_with_error_in_them_still_collapse() {
    let raw = lines("test error::parse_error_", 45, " ... ok");
    let out = compact_shell_output(&raw);
    assert!(out.contains("[... 41 passing tests omitted ...]"), "{out}");
}

#[test]
fn collapses_jest_and_vitest_pass_lines_but_keeps_failures() {
    let mut raw = lines("PASS src/a", 25, ".test.ts");
    raw.push_str("FAIL src/bad.test.ts\n");
    raw.push_str(&lines("✓ case ", 26, ""));
    raw.push_str("✕ case broken\n");
    let out = compact_shell_output(&raw);
    assert!(out.contains("FAIL src/bad.test.ts"));
    assert!(out.contains("✕ case broken"));
    assert!(out.contains("[... 21 passing tests omitted ...]"), "{out}");
    assert!(out.contains("[... 22 passing tests omitted ...]"), "{out}");
}

#[test]
fn short_pass_run_under_threshold_is_untouched() {
    let mut raw = lines("test t", 14, " ... ok");
    raw.push_str(&lines("filler ", 40, ""));
    let out = compact_shell_output(&raw);
    assert!(!out.contains("passing tests omitted"));
    assert!(out.contains("test t7 ... ok"));
}

#[test]
fn empty_input_stays_empty() {
    assert_eq!(compact_shell_output(""), "");
}

#[test]
fn keeps_missing_trailing_newline() {
    assert_eq!(compact_shell_output("a\nb"), "a\nb");
}
