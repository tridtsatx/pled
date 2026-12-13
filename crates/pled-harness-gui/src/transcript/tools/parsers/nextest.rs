//! Parser for `cargo nextest` test output.

use super::super::ansi::contains_truncation_marker;
use super::cargo_test::{TestFailureBuilder, count_test_cases, flush_failure, push_grouped_case};
use super::{TestCaseItem, TestCaseStatus, TestFailure, TestGroup, TestRunView};

pub(super) fn looks_like_nextest(output: &str) -> bool {
    output.lines().any(|line| {
        let t = line.trim_start();
        (t.starts_with("Starting ") && t.contains(" tests across "))
            || (t.starts_with("Summary [") && t.contains(" tests run:"))
            || parse_nextest_status_line(t).is_some()
    })
}

pub(super) fn parse_nextest(output: &str) -> Option<TestRunView> {
    let mut cases_by_group: Vec<(String, Vec<TestCaseItem>)> = Vec::new();
    let mut failures: Vec<TestFailure> = Vec::new();
    let mut active_failure: Option<TestFailureBuilder> = None;

    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut ignored = 0usize;
    let mut summary_counts: Option<(usize, usize, usize, Option<String>)> = None;
    let mut saw_status = false;
    let mut in_summary_section = false;

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();

        if trimmed.starts_with("------------") {
            flush_failure(&mut active_failure, &mut failures);
            continue;
        }

        if let Some((p, f, i, dur)) = parse_nextest_summary_line(trimmed) {
            flush_failure(&mut active_failure, &mut failures);
            summary_counts = Some((p, f, i, dur));
            in_summary_section = true;
            continue;
        }

        if let Some((status, binary, test_name)) = parse_nextest_status_line(trimmed) {
            saw_status = true;
            flush_failure(&mut active_failure, &mut failures);

            if in_summary_section {
                continue;
            }

            match status {
                TestCaseStatus::Passed => passed += 1,
                TestCaseStatus::Failed => {
                    failed += 1;
                    active_failure = Some(TestFailureBuilder::new(test_name.clone()));
                }
                TestCaseStatus::Ignored => ignored += 1,
            }
            push_grouped_case(
                &mut cases_by_group,
                binary,
                TestCaseItem {
                    name: test_name,
                    status,
                },
            );
            continue;
        }

        if trimmed.starts_with("Canceling due to test failure") {
            flush_failure(&mut active_failure, &mut failures);
            continue;
        }

        if let Some(builder) = active_failure.as_mut() {
            if matches!(trimmed, "stdout ───" | "stderr ───")
                || (trimmed.starts_with("--- ") && trimmed.ends_with(" ---"))
            {
                continue;
            }
            builder.push_line(raw_line);
        }
    }

    flush_failure(&mut active_failure, &mut failures);

    if !saw_status && summary_counts.is_none() {
        return None;
    }

    let missing_summary = summary_counts.is_none();
    let (final_passed, final_failed, final_ignored, duration) = match summary_counts {
        Some((p, f, i, dur)) => (p, f, i, dur),
        None => (passed, failed, ignored, None),
    };

    let groups = cases_by_group
        .into_iter()
        .map(|(name, tests)| {
            let (p, f, i) = count_test_cases(&tests);
            TestGroup {
                name,
                total_count: p + f + i,
                passed_count: p,
                failed_count: f,
                ignored_count: i,
                tests,
            }
        })
        .collect();

    let truncated = contains_truncation_marker(output) || missing_summary;

    Some(TestRunView {
        runner: "cargo nextest".to_owned(),
        passed: final_passed,
        failed: final_failed,
        ignored: final_ignored,
        duration,
        truncated,
        failures,
        groups,
    })
}

fn parse_nextest_status_line(trimmed: &str) -> Option<(TestCaseStatus, String, String)> {
    let after_retry = if let Some(rest) = trimmed.strip_prefix("TRY ") {
        let (_, tail) = rest.split_once(' ')?;
        tail.trim_start()
    } else {
        trimmed
    };

    let (status, rest) = if let Some(r) = after_retry.strip_prefix("PASS ") {
        (TestCaseStatus::Passed, r)
    } else if let Some(r) = after_retry
        .strip_prefix("FAIL ")
        .or_else(|| after_retry.strip_prefix("TIMEOUT "))
        .or_else(|| after_retry.strip_prefix("ABORT "))
        .or_else(|| after_retry.strip_prefix("LEAK "))
    {
        (TestCaseStatus::Failed, r)
    } else {
        let r = after_retry.strip_prefix("SKIP ")?;
        (TestCaseStatus::Ignored, r)
    };

    let after_bracket = rest
        .trim_start()
        .strip_prefix('[')?
        .split_once(']')?
        .1
        .trim();
    let (binary, test_name) = match after_bracket.split_once(' ') {
        Some((bin, name)) => (bin.trim().to_owned(), name.trim().to_owned()),
        None => ("tests".to_owned(), after_bracket.to_owned()),
    };
    (!test_name.is_empty()).then_some((status, binary, test_name))
}

fn parse_nextest_summary_line(trimmed: &str) -> Option<(usize, usize, usize, Option<String>)> {
    let rest = trimmed.strip_prefix("Summary [")?;
    let (dur_raw, tail) = rest.split_once(']')?;
    let duration = (!dur_raw.trim().is_empty()).then(|| dur_raw.trim().to_owned());
    let (_, stats) = tail.split_once(':')?;

    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut ignored = 0usize;
    for part in stats.split(',') {
        let p = part.trim();
        let Some(num_str) = p.split_whitespace().next() else {
            continue;
        };
        let Ok(num) = num_str.parse::<usize>() else {
            continue;
        };
        if p.contains("passed") {
            passed = num;
        } else if p.contains("failed") || p.contains("timed out") {
            failed += num;
        } else if p.contains("skipped") {
            ignored += num;
        }
    }

    Some((passed, failed, ignored, duration))
}
