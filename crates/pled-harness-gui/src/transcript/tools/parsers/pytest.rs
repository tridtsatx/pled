//! Parser for `pytest` test output (verbose, quiet, failures, and truncated output).

use super::super::ansi::contains_truncation_marker;
use super::{TestCaseItem, TestCaseStatus, TestFailure, TestGroup, TestRunView};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PytestSection {
    Body,
    Failures,
    ShortSummary,
}

/// Parses ANSI-stripped `pytest` output into [`TestRunView`].
pub fn parse_pytest(output: &str) -> Option<TestRunView> {
    let mut section = PytestSection::Body;
    let mut groups_map: Vec<(String, Vec<TestCaseItem>)> = Vec::new();
    let mut failures: Vec<TestFailure> = Vec::new();
    let mut active_failure: Option<PytestFailureBuilder> = None;

    let mut verbose_passed = 0usize;
    let mut verbose_failed = 0usize;
    let mut verbose_ignored = 0usize;
    let mut dot_passed = 0usize;
    let mut dot_failed = 0usize;
    let mut dot_ignored = 0usize;
    let mut summary: Option<(usize, usize, usize, Option<String>)> = None;
    let mut saw_pytest_signal = false;

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();

        if trimmed.starts_with("====") && trimmed.ends_with("====") {
            let inner = trimmed.trim_matches('=').trim();
            if inner.eq_ignore_ascii_case("FAILURES") || inner.eq_ignore_ascii_case("ERRORS") {
                section = PytestSection::Failures;
                saw_pytest_signal = true;
                flush_pytest_failure(&mut active_failure, &mut failures);
                continue;
            }
            if inner.eq_ignore_ascii_case("short test summary info") {
                section = PytestSection::ShortSummary;
                saw_pytest_signal = true;
                flush_pytest_failure(&mut active_failure, &mut failures);
                continue;
            }
            if inner.eq_ignore_ascii_case("test session starts") {
                saw_pytest_signal = true;
                continue;
            }
        }

        if let Some(parsed_sum) = parse_pytest_summary_line(trimmed) {
            saw_pytest_signal = true;
            flush_pytest_failure(&mut active_failure, &mut failures);
            summary = Some(parsed_sum);
            continue;
        }

        match section {
            PytestSection::Body => {
                if let Some((node_id, status)) = parse_pytest_verbose_line(trimmed) {
                    saw_pytest_signal = true;
                    match status {
                        TestCaseStatus::Passed => verbose_passed += 1,
                        TestCaseStatus::Failed => verbose_failed += 1,
                        TestCaseStatus::Ignored => verbose_ignored += 1,
                    }
                    let (file, name) = split_pytest_node_id(&node_id);
                    push_pytest_case(&mut groups_map, file, TestCaseItem { name, status });
                } else if let Some((p, f, i)) = parse_pytest_progress_dots(trimmed) {
                    saw_pytest_signal = true;
                    dot_passed += p;
                    dot_failed += f;
                    dot_ignored += i;
                } else if trimmed.starts_with("collected ") && trimmed.contains(" item") {
                    saw_pytest_signal = true;
                }
            }
            PytestSection::Failures => {
                if let Some(name) = parse_pytest_failure_heading(trimmed) {
                    saw_pytest_signal = true;
                    flush_pytest_failure(&mut active_failure, &mut failures);
                    active_failure = Some(PytestFailureBuilder::new(name));
                    continue;
                }
                if let Some(builder) = active_failure.as_mut() {
                    builder.push_line(raw_line);
                }
            }
            PytestSection::ShortSummary => {
                if let Some((node_id, msg)) = parse_short_summary_line(trimmed) {
                    saw_pytest_signal = true;
                    merge_short_summary_failure(&mut failures, &node_id, &msg);
                }
            }
        }
    }

    flush_pytest_failure(&mut active_failure, &mut failures);

    if !saw_pytest_signal && summary.is_none() && failures.is_empty() {
        return None;
    }

    let missing_summary = summary.is_none();
    let (passed, failed, ignored, duration) = match summary {
        Some((p, f, i, dur)) => (p, f, i, dur),
        None => {
            if verbose_passed + verbose_failed + verbose_ignored > 0 {
                (verbose_passed, verbose_failed, verbose_ignored, None)
            } else {
                (dot_passed, dot_failed, dot_ignored, None)
            }
        }
    };

    let groups = groups_map
        .into_iter()
        .map(|(name, tests)| {
            let mut p = 0usize;
            let mut f = 0usize;
            let mut i = 0usize;
            for t in &tests {
                match t.status {
                    TestCaseStatus::Passed => p += 1,
                    TestCaseStatus::Failed => f += 1,
                    TestCaseStatus::Ignored => i += 1,
                }
            }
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
        runner: "pytest".to_owned(),
        passed,
        failed,
        ignored,
        duration,
        truncated,
        failures,
        groups,
    })
}

fn parse_pytest_verbose_line(trimmed: &str) -> Option<(String, TestCaseStatus)> {
    // Strip trailing `[ 50%]` progress indicator if present.
    let without_pct = if trimmed.ends_with(']') {
        if let Some((head, pct)) = trimmed.rsplit_once('[') {
            if pct.trim_end_matches(']').trim().ends_with('%') {
                head.trim_end()
            } else {
                trimmed
            }
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    let (node, status) = if let Some(left) = without_pct.strip_suffix(" PASSED") {
        (left, TestCaseStatus::Passed)
    } else if let Some(left) = without_pct
        .strip_suffix(" FAILED")
        .or_else(|| without_pct.strip_suffix(" ERROR"))
    {
        (left, TestCaseStatus::Failed)
    } else if let Some(left) = without_pct
        .strip_suffix(" SKIPPED")
        .or_else(|| without_pct.strip_suffix(" XFAIL"))
    {
        (left, TestCaseStatus::Ignored)
    } else if let Some((left, _)) = without_pct.split_once(" SKIPPED (") {
        (left, TestCaseStatus::Ignored)
    } else {
        return None;
    };

    let node = node.trim();
    (!node.is_empty() && node.contains("::")).then(|| (node.to_owned(), status))
}

fn parse_pytest_progress_dots(trimmed: &str) -> Option<(usize, usize, usize)> {
    let head = if trimmed.ends_with(']') {
        if let Some((left, pct)) = trimmed.rsplit_once('[') {
            if pct.trim_end_matches(']').trim().ends_with('%') {
                left.trim()
            } else {
                trimmed
            }
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    if head.is_empty()
        || !head
            .chars()
            .all(|c| matches!(c, '.' | 'F' | 'E' | 's' | 'x' | 'X'))
    {
        return None;
    }

    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut ignored = 0usize;
    for ch in head.chars() {
        match ch {
            '.' => passed += 1,
            'F' | 'E' => failed += 1,
            's' | 'x' | 'X' => ignored += 1,
            _ => {}
        }
    }
    Some((passed, failed, ignored))
}

fn parse_pytest_failure_heading(trimmed: &str) -> Option<String> {
    if !trimmed.starts_with('_') || !trimmed.ends_with('_') {
        return None;
    }
    let name = trimmed.trim_matches('_').trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn parse_pytest_summary_line(trimmed: &str) -> Option<(usize, usize, usize, Option<String>)> {
    let inner = trimmed.trim_matches('=').trim();
    let (stats_part, duration) = if let Some((left, right)) = inner.rsplit_once(" in ") {
        let dur = right.split_whitespace().next().map(str::to_owned);
        (left.trim(), dur)
    } else {
        (inner, None)
    };

    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut ignored = 0usize;
    let mut matched = false;

    for part in stats_part.split(',') {
        let mut tokens = part.split_whitespace();
        let Some(num_str) = tokens.next() else {
            continue;
        };
        let Some(label) = tokens.next() else {
            continue;
        };
        let Ok(num) = num_str.parse::<usize>() else {
            continue;
        };
        match label {
            "passed" => {
                passed += num;
                matched = true;
            }
            "failed" | "error" | "errors" => {
                failed += num;
                matched = true;
            }
            "skipped" | "xfailed" | "xpassed" | "deselected" => {
                ignored += num;
                matched = true;
            }
            _ => {}
        }
    }

    matched.then_some((passed, failed, ignored, duration))
}

fn parse_short_summary_line(trimmed: &str) -> Option<(String, String)> {
    let rest = trimmed
        .strip_prefix("FAILED ")
        .or_else(|| trimmed.strip_prefix("ERROR "))?;
    let (node_id, msg) = match rest.split_once(" - ") {
        Some((id, m)) => (id.trim(), m.trim()),
        None => (rest.trim(), ""),
    };
    (!node_id.is_empty()).then(|| (node_id.to_owned(), msg.to_owned()))
}

fn merge_short_summary_failure(failures: &mut Vec<TestFailure>, node_id: &str, msg: &str) {
    let (_, short_name) = split_pytest_node_id(node_id);
    if let Some(existing) = failures
        .iter_mut()
        .find(|f| f.name == short_name || f.name == node_id)
    {
        existing.name = node_id.to_owned();
        if existing.message.is_empty() && !msg.is_empty() {
            existing.message.push(msg.to_owned());
        }
        return;
    }

    let mut message = Vec::new();
    if !msg.is_empty() {
        message.push(msg.to_owned());
    }
    failures.push(TestFailure {
        name: node_id.to_owned(),
        location: None,
        expected: None,
        received: None,
        message,
    });
}

fn split_pytest_node_id(node_id: &str) -> (String, String) {
    match node_id.split_once("::") {
        Some((file, rest)) => (file.to_owned(), rest.to_owned()),
        None => ("pytest".to_owned(), node_id.to_owned()),
    }
}

fn push_pytest_case(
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

struct PytestFailureBuilder {
    name: String,
    location: Option<String>,
    expected: Option<String>,
    received: Option<String>,
    message: Vec<String>,
}

impl PytestFailureBuilder {
    fn new(name: String) -> Self {
        Self {
            name,
            location: None,
            expected: None,
            received: None,
            message: Vec::new(),
        }
    }

    fn push_line(&mut self, raw_line: &str) {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(after_e) = trimmed.strip_prefix("E   ") {
            let e_trimmed = after_e.trim();
            if let Some((recv, exp)) = parse_pytest_assert_eq(e_trimmed) {
                self.received = Some(recv);
                self.expected = Some(exp);
            } else if let Some(exp) = e_trimmed.strip_prefix("- ")
                && self.expected.is_none()
            {
                self.expected = Some(exp.trim().to_owned());
            } else if let Some(recv) = e_trimmed.strip_prefix("+ ")
                && self.received.is_none()
            {
                self.received = Some(recv.trim().to_owned());
            }
            self.message.push(e_trimmed.to_owned());
            return;
        }
        if is_pytest_location_line(trimmed) {
            if let Some((loc, _)) = trimmed.rsplit_once(':') {
                self.location = Some(loc.trim().to_owned());
            }
            return;
        }
        if trimmed.starts_with("> ") {
            self.message.push(trimmed.to_owned());
        }
    }

    fn finish(self) -> TestFailure {
        TestFailure {
            name: self.name,
            location: self.location,
            expected: self.expected,
            received: self.received,
            message: self.message,
        }
    }
}

fn parse_pytest_assert_eq(line: &str) -> Option<(String, String)> {
    let body = line
        .strip_prefix("AssertionError: assert ")
        .or_else(|| line.strip_prefix("assert "))?;
    let (left, right) = body.split_once(" == ")?;
    Some((left.trim().to_owned(), right.trim().to_owned()))
}

fn is_pytest_location_line(trimmed: &str) -> bool {
    let Some((file_and_line, _exc)) = trimmed.split_once(": ") else {
        return false;
    };
    let Some((file, line_str)) = file_and_line.rsplit_once(':') else {
        return false;
    };
    file.ends_with(".py") && line_str.chars().all(|c| c.is_ascii_digit()) && !line_str.is_empty()
}

fn flush_pytest_failure(builder: &mut Option<PytestFailureBuilder>, out: &mut Vec<TestFailure>) {
    if let Some(b) = builder.take() {
        out.push(b.finish());
    }
}

#[cfg(test)]
#[path = "pytest_tests.rs"]
mod pytest_tests;
