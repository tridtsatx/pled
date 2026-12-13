//! Parsers for `cargo test` and `cargo nextest` output.

use super::super::ansi::contains_truncation_marker;
use super::nextest::{looks_like_nextest, parse_nextest};
use super::{TestCaseItem, TestCaseStatus, TestFailure, TestGroup, TestRunView};

/// Parses `cargo test` or `cargo nextest` ANSI-stripped output into [`TestRunView`].
pub fn parse_cargo_test(output: &str) -> Option<TestRunView> {
    if looks_like_nextest(output)
        && let Some(view) = parse_nextest(output)
    {
        return Some(view);
    }
    parse_standard_cargo_test(output)
}

fn parse_standard_cargo_test(output: &str) -> Option<TestRunView> {
    let mut groups: Vec<TestGroup> = Vec::new();
    let mut failures: Vec<TestFailure> = Vec::new();

    let mut current_group_name: Option<String> = None;
    let mut current_tests: Vec<TestCaseItem> = Vec::new();
    let mut saw_any_test_signal = false;
    let mut total_passed = 0usize;
    let mut total_failed = 0usize;
    let mut total_ignored = 0usize;
    let mut saw_result_summary = false;
    let mut total_duration_secs = 0.0f64;
    let mut saw_duration = false;

    let mut in_failures_stdout = false;
    let mut active_failure: Option<TestFailureBuilder> = None;

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();

        if let Some(suite_name) = parse_running_header(trimmed) {
            flush_cargo_group(
                &mut groups,
                &mut current_group_name,
                &mut current_tests,
                None,
            );
            current_group_name = Some(suite_name);
            in_failures_stdout = false;
            flush_failure(&mut active_failure, &mut failures);
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("running ")
            && rest.contains(" test")
        {
            saw_any_test_signal = true;
            if current_group_name.is_none() {
                current_group_name = Some("tests".to_owned());
            }
            continue;
        }

        if trimmed == "failures:" {
            in_failures_stdout = true;
            flush_failure(&mut active_failure, &mut failures);
            continue;
        }

        if let Some(summary) = parse_test_result_line(trimmed) {
            saw_any_test_signal = true;
            saw_result_summary = true;
            in_failures_stdout = false;
            flush_failure(&mut active_failure, &mut failures);

            total_passed += summary.passed;
            total_failed += summary.failed;
            total_ignored += summary.ignored;
            if let Some(secs) = summary.duration_secs {
                total_duration_secs += secs;
                saw_duration = true;
            }

            flush_cargo_group(
                &mut groups,
                &mut current_group_name,
                &mut current_tests,
                Some((summary.passed, summary.failed, summary.ignored)),
            );
            continue;
        }

        if in_failures_stdout {
            if let Some(name) = parse_failure_block_header(trimmed) {
                flush_failure(&mut active_failure, &mut failures);
                active_failure = Some(TestFailureBuilder::new(name));
                saw_any_test_signal = true;
                continue;
            }
            if let Some(builder) = active_failure.as_mut() {
                builder.push_line(raw_line);
                continue;
            }
        }

        if let Some((name, status)) = parse_cargo_test_case_line(trimmed) {
            saw_any_test_signal = true;
            in_failures_stdout = false;
            if current_group_name.is_none() {
                current_group_name = Some("tests".to_owned());
            }
            current_tests.push(TestCaseItem { name, status });
        }
    }

    flush_failure(&mut active_failure, &mut failures);

    let had_dangling_tests = !current_tests.is_empty();
    if had_dangling_tests || current_group_name.is_some() {
        let counted = count_test_cases(&current_tests);
        if !saw_result_summary || had_dangling_tests {
            total_passed += counted.0;
            total_failed += counted.1;
            total_ignored += counted.2;
        }
        flush_cargo_group(
            &mut groups,
            &mut current_group_name,
            &mut current_tests,
            None,
        );
    }

    if !saw_any_test_signal && failures.is_empty() {
        return None;
    }

    if groups.len() == 1 && groups[0].name == "tests" && !groups[0].tests.is_empty() {
        groups = split_by_module_prefix(&groups[0].tests);
    }

    let truncated = contains_truncation_marker(output) || !saw_result_summary || had_dangling_tests;
    let duration = saw_duration.then(|| format_secs(total_duration_secs));

    Some(TestRunView {
        runner: "cargo test".to_owned(),
        passed: total_passed,
        failed: total_failed,
        ignored: total_ignored,
        duration,
        truncated,
        failures,
        groups,
    })
}

fn parse_running_header(trimmed: &str) -> Option<String> {
    if let Some(rest) = trimmed.strip_prefix("Running ") {
        let name = rest.split(" (").next().unwrap_or(rest).trim();
        let name = name.strip_prefix("unittests ").unwrap_or(name);
        return (!name.is_empty()).then(|| name.to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix("Doc-tests ") {
        let name = rest.trim();
        return (!name.is_empty()).then(|| format!("doctests {name}"));
    }
    None
}

fn parse_cargo_test_case_line(trimmed: &str) -> Option<(String, TestCaseStatus)> {
    let rest = trimmed.strip_prefix("test ")?;
    let (name, outcome) = rest.rsplit_once(" ... ")?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let outcome = outcome.trim();
    let status = if outcome == "ok" {
        TestCaseStatus::Passed
    } else if outcome == "FAILED" {
        TestCaseStatus::Failed
    } else if outcome == "ignored" || outcome.starts_with("ignored,") {
        TestCaseStatus::Ignored
    } else {
        return None;
    };
    Some((name.to_owned(), status))
}

fn parse_failure_block_header(trimmed: &str) -> Option<String> {
    let inner = trimmed.strip_prefix("---- ")?.strip_suffix(" ----")?;
    let name = inner
        .strip_suffix(" stdout")
        .or_else(|| inner.strip_suffix(" stderr"))
        .unwrap_or(inner)
        .trim();
    (!name.is_empty()).then(|| name.to_owned())
}

struct SummaryCounts {
    passed: usize,
    failed: usize,
    ignored: usize,
    duration_secs: Option<f64>,
}

fn parse_test_result_line(trimmed: &str) -> Option<SummaryCounts> {
    let rest = trimmed.strip_prefix("test result:")?.trim();
    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut ignored = 0usize;
    let mut duration_secs = None;
    let mut matched_any = false;

    for part in rest.split(';') {
        let p = part.trim();
        if let Some(num) = p
            .split_whitespace()
            .rev()
            .nth(1)
            .and_then(|n| n.parse::<usize>().ok())
        {
            if p.ends_with("passed") {
                passed = num;
                matched_any = true;
            } else if p.ends_with("failed") {
                failed = num;
                matched_any = true;
            } else if p.ends_with("ignored") {
                ignored = num;
                matched_any = true;
            }
        }
        if let Some(after_in) = p.strip_prefix("finished in ")
            && let Some(sec_str) = after_in.trim().strip_suffix('s')
        {
            duration_secs = sec_str.trim().parse::<f64>().ok();
        }
    }

    matched_any.then_some(SummaryCounts {
        passed,
        failed,
        ignored,
        duration_secs,
    })
}

fn flush_cargo_group(
    groups: &mut Vec<TestGroup>,
    name: &mut Option<String>,
    tests: &mut Vec<TestCaseItem>,
    summary: Option<(usize, usize, usize)>,
) {
    let Some(group_name) = name.take() else {
        tests.clear();
        return;
    };
    let taken = std::mem::take(tests);
    let (p, f, i) = summary.unwrap_or_else(|| count_test_cases(&taken));
    let total = p + f + i;
    if total == 0 && taken.is_empty() {
        return;
    }
    groups.push(TestGroup {
        name: group_name,
        total_count: total,
        passed_count: p,
        failed_count: f,
        ignored_count: i,
        tests: taken,
    });
}

fn split_by_module_prefix(tests: &[TestCaseItem]) -> Vec<TestGroup> {
    let mut buckets: Vec<(String, Vec<TestCaseItem>)> = Vec::new();
    for item in tests {
        let (group, short_name) = match item.name.rsplit_once("::") {
            Some((prefix, tail)) => (prefix.to_owned(), tail.to_owned()),
            None => ("tests".to_owned(), item.name.clone()),
        };
        push_grouped_case(
            &mut buckets,
            group,
            TestCaseItem {
                name: short_name,
                status: item.status,
            },
        );
    }
    buckets
        .into_iter()
        .map(|(name, cases)| {
            let (p, f, i) = count_test_cases(&cases);
            TestGroup {
                name,
                total_count: p + f + i,
                passed_count: p,
                failed_count: f,
                ignored_count: i,
                tests: cases,
            }
        })
        .collect()
}

pub(super) fn push_grouped_case(
    buckets: &mut Vec<(String, Vec<TestCaseItem>)>,
    group: String,
    case: TestCaseItem,
) {
    if let Some((_, list)) = buckets.iter_mut().find(|(name, _)| *name == group) {
        list.push(case);
    } else {
        buckets.push((group, vec![case]));
    }
}

pub(super) fn count_test_cases(cases: &[TestCaseItem]) -> (usize, usize, usize) {
    let mut p = 0usize;
    let mut f = 0usize;
    let mut i = 0usize;
    for case in cases {
        match case.status {
            TestCaseStatus::Passed => p += 1,
            TestCaseStatus::Failed => f += 1,
            TestCaseStatus::Ignored => i += 1,
        }
    }
    (p, f, i)
}

fn format_secs(secs: f64) -> String {
    if secs < 10.0 {
        format!("{secs:.2}s")
    } else {
        format!("{secs:.1}s")
    }
}

pub(super) struct TestFailureBuilder {
    name: String,
    location: Option<String>,
    left: Option<String>,
    right: Option<String>,
    explicit_expected: Option<String>,
    explicit_received: Option<String>,
    message: Vec<String>,
}

impl TestFailureBuilder {
    pub(super) fn new(name: String) -> Self {
        Self {
            name,
            location: None,
            left: None,
            right: None,
            explicit_expected: None,
            explicit_received: None,
            message: Vec::new(),
        }
    }

    pub(super) fn push_line(&mut self, raw_line: &str) {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with("note: run with `RUST_BACKTRACE=") {
            return;
        }
        if self.location.is_none()
            && let Some(loc) = parse_panic_location(trimmed)
        {
            self.location = Some(loc);
        }
        if let Some(val) = trimmed.strip_prefix("left:") {
            self.left = Some(clean_assertion_val(val));
            return;
        }
        if let Some(val) = trimmed.strip_prefix("right:") {
            self.right = Some(clean_assertion_val(val));
            return;
        }
        if let Some(val) = trimmed.strip_prefix("expected:") {
            self.explicit_expected = Some(val.trim().to_owned());
            return;
        }
        if let Some(val) = trimmed
            .strip_prefix("received:")
            .or_else(|| trimmed.strip_prefix("actual:"))
        {
            self.explicit_received = Some(val.trim().to_owned());
            return;
        }
        self.message.push(trimmed.to_owned());
    }

    fn finish(self) -> TestFailure {
        let expected = self.explicit_expected.or(self.right);
        let received = self.explicit_received.or(self.left);
        TestFailure {
            name: self.name,
            location: self.location,
            expected,
            received,
            message: self.message,
        }
    }
}

pub(super) fn flush_failure(builder: &mut Option<TestFailureBuilder>, out: &mut Vec<TestFailure>) {
    if let Some(b) = builder.take() {
        out.push(b.finish());
    }
}

fn clean_assertion_val(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_suffix(',')
        .unwrap_or(trimmed)
        .trim()
        .to_owned()
}

fn parse_panic_location(trimmed: &str) -> Option<String> {
    let (_, after) = trimmed.split_once("panicked at ")?;
    let candidate = after.trim().trim_end_matches(':');
    if let Some((_, tail)) = candidate.rsplit_once(", ") {
        return Some(tail.trim().to_owned());
    }
    (!candidate.is_empty()).then(|| candidate.to_owned())
}

#[cfg(test)]
#[path = "cargo_test_tests.rs"]
mod cargo_test_tests;
