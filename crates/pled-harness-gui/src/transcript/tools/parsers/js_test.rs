//! Parser for `vitest` and `jest` output (counts, test groups, and expected/received failures).

use super::super::ansi::contains_truncation_marker;
use super::{TestCaseItem, TestCaseStatus, TestFailure, TestGroup, TestRunView};

/// Parses ANSI-stripped `vitest` or `jest` output into [`TestRunView`].
pub fn parse_js_tests(command: &str, output: &str) -> Option<TestRunView> {
    let is_jest = detect_jest(command, output);
    let runner = if is_jest { "jest" } else { "vitest" };

    let mut groups: Vec<TestGroup> = Vec::new();
    let mut active_group_idx: Option<usize> = None;

    let mut failures: Vec<TestFailure> = Vec::new();
    let mut active_failure: Option<JsFailureBuilder> = None;
    let mut inline_vitest_failure: Option<String> = None;

    let mut summary_tests: Option<(usize, usize, usize)> = None;
    let mut duration: Option<String> = None;
    let mut saw_signal = false;
    let mut in_vitest_failed_section = false;

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if let Some((p, f, i)) = parse_vitest_tests_summary(trimmed) {
            saw_signal = true;
            summary_tests = Some((p, f, i));
            flush_js_failure(&mut active_failure, &mut failures);
            continue;
        }
        if let Some((p, f, i)) = parse_jest_tests_summary(trimmed) {
            saw_signal = true;
            summary_tests = Some((p, f, i));
            flush_js_failure(&mut active_failure, &mut failures);
            continue;
        }
        if trimmed.starts_with("Test Files ") || trimmed.starts_with("Test Suites:") {
            saw_signal = true;
            flush_js_failure(&mut active_failure, &mut failures);
            continue;
        }
        if let Some(dur) = parse_duration_line(trimmed) {
            duration = Some(dur);
            continue;
        }

        if trimmed.contains("Failed Tests") && trimmed.contains('⎯') {
            saw_signal = true;
            in_vitest_failed_section = true;
            active_group_idx = None;
            inline_vitest_failure = None;
            flush_js_failure(&mut active_failure, &mut failures);
            continue;
        }

        // Vitest failure block header: `FAIL  session-list.test.ts > sorts waiting sessions first`
        if let Some(rest) = trimmed.strip_prefix("FAIL  ")
            && (in_vitest_failed_section || rest.contains(" > "))
        {
            saw_signal = true;
            flush_js_failure(&mut active_failure, &mut failures);
            active_failure = Some(JsFailureBuilder::new(rest.trim().to_owned()));
            continue;
        }

        // Jest failure block header: `● session list › sorts waiting sessions first`
        if let Some(rest) = trimmed.strip_prefix("● ") {
            saw_signal = true;
            flush_js_failure(&mut active_failure, &mut failures);
            active_failure = Some(JsFailureBuilder::new(rest.trim().to_owned()));
            continue;
        }

        if let Some(builder) = active_failure.as_mut() {
            builder.push_line(raw_line);
            continue;
        }

        // Jest top-level `PASS path` / `FAIL path`
        if let Some((file, status)) = parse_jest_suite_line(trimmed) {
            saw_signal = true;
            let idx = groups.len();
            groups.push(TestGroup {
                name: file,
                total_count: 1,
                passed_count: usize::from(status == TestCaseStatus::Passed),
                failed_count: usize::from(status == TestCaseStatus::Failed),
                ignored_count: usize::from(status == TestCaseStatus::Ignored),
                tests: Vec::new(),
            });
            active_group_idx = Some(idx);
            continue;
        }

        // Vitest file summary line: ` ✓ meter.test.ts (14 tests) 212ms`
        if let Some(group) = parse_vitest_file_line(trimmed) {
            saw_signal = true;
            inline_vitest_failure = None;
            groups.push(group);
            active_group_idx = Some(groups.len() - 1);
            continue;
        }

        // Vitest/Jest indented test case line: `✓ name` / `× name` / `↓ name`
        if let Some((name, status)) = parse_js_case_line(trimmed) {
            saw_signal = true;
            if let Some(idx) = active_group_idx
                && let Some(group) = groups.get_mut(idx)
            {
                group.tests.push(TestCaseItem {
                    name: name.clone(),
                    status,
                });
            }
            if status == TestCaseStatus::Failed {
                let prefix = active_group_idx
                    .and_then(|idx| groups.get(idx))
                    .map(|g| format!("{} > {name}", g.name))
                    .unwrap_or(name);
                inline_vitest_failure = Some(prefix);
            } else {
                inline_vitest_failure = None;
            }
            continue;
        }

        // Inline Vitest error line under `× test name`: `→ expected [...] to deeply equal [...]`
        if let Some(err_line) = trimmed.strip_prefix("→ ")
            && let Some(fail_name) = inline_vitest_failure.take()
        {
            saw_signal = true;
            let (expected, received) = parse_chai_expected_received(err_line)
                .map(|(e, r)| (Some(e), Some(r)))
                .unwrap_or((None, None));
            upsert_failure(
                &mut failures,
                TestFailure {
                    name: fail_name,
                    location: None,
                    expected,
                    received,
                    message: vec![err_line.trim().to_owned()],
                },
            );
        }
    }

    flush_js_failure(&mut active_failure, &mut failures);

    if !saw_signal && summary_tests.is_none() && failures.is_empty() {
        return None;
    }

    // Reconcile group counts from parsed child tests when Jest/Vitest file header didn't carry counts.
    for group in &mut groups {
        if !group.tests.is_empty() && group.total_count <= 1 {
            let mut p = 0usize;
            let mut f = 0usize;
            let mut i = 0usize;
            for t in &group.tests {
                match t.status {
                    TestCaseStatus::Passed => p += 1,
                    TestCaseStatus::Failed => f += 1,
                    TestCaseStatus::Ignored => i += 1,
                }
            }
            group.passed_count = p;
            group.failed_count = f;
            group.ignored_count = i;
            group.total_count = p + f + i;
        }
    }

    let (passed, failed, ignored) = match summary_tests {
        Some(counts) => counts,
        None => {
            let mut p = 0usize;
            let mut f = 0usize;
            let mut i = 0usize;
            for g in &groups {
                p += g.passed_count;
                f += g.failed_count;
                i += g.ignored_count;
            }
            if f == 0 && !failures.is_empty() {
                f = failures.len();
            }
            (p, f, i)
        }
    };

    let truncated = contains_truncation_marker(output) || summary_tests.is_none();

    Some(TestRunView {
        runner: runner.to_owned(),
        passed,
        failed,
        ignored,
        duration,
        truncated,
        failures,
        groups,
    })
}

fn detect_jest(command: &str, output: &str) -> bool {
    if output.contains("Test Suites:") || output.lines().any(|l| l.trim_start().starts_with("● "))
    {
        return true;
    }
    if output.contains("Test Files") || output.contains("vitest") {
        return false;
    }
    command.to_ascii_lowercase().contains("jest")
}

fn parse_vitest_file_line(trimmed: &str) -> Option<TestGroup> {
    let rest = trimmed
        .strip_prefix("✓ ")
        .or_else(|| trimmed.strip_prefix("× "))
        .or_else(|| trimmed.strip_prefix("❯ "))
        .or_else(|| trimmed.strip_prefix("↓ "))?;
    let (name, paren_part) = rest.split_once(" (")?;
    let inside = paren_part.split_once(')')?.0;
    if !inside.contains("test") {
        return None;
    }

    let mut total = 0usize;
    let mut failed = 0usize;
    let mut ignored = 0usize;
    for seg in inside.split('|') {
        let s = seg.trim();
        let Some(num) = s
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<usize>().ok())
        else {
            continue;
        };
        if s.contains("test") {
            total = num;
        } else if s.contains("failed") {
            failed = num;
        } else if s.contains("skipped") || s.contains("todo") {
            ignored += num;
        }
    }
    let passed = total.saturating_sub(failed + ignored);

    Some(TestGroup {
        name: name.trim().to_owned(),
        total_count: total,
        passed_count: passed,
        failed_count: failed,
        ignored_count: ignored,
        tests: Vec::new(),
    })
}

fn parse_jest_suite_line(trimmed: &str) -> Option<(String, TestCaseStatus)> {
    if let Some(rest) = trimmed.strip_prefix("PASS ") {
        return Some((rest.trim().to_owned(), TestCaseStatus::Passed));
    }
    if let Some(rest) = trimmed.strip_prefix("FAIL ")
        && !rest.contains(" > ")
    {
        return Some((rest.trim().to_owned(), TestCaseStatus::Failed));
    }
    None
}

fn parse_js_case_line(trimmed: &str) -> Option<(String, TestCaseStatus)> {
    let (status, rest) = if let Some(r) = trimmed.strip_prefix("✓ ") {
        (TestCaseStatus::Passed, r)
    } else if let Some(r) = trimmed
        .strip_prefix("× ")
        .or_else(|| trimmed.strip_prefix("✕ "))
    {
        (TestCaseStatus::Failed, r)
    } else {
        let r = trimmed
            .strip_prefix("↓ ")
            .or_else(|| trimmed.strip_prefix("○ "))?;
        (TestCaseStatus::Ignored, r)
    };

    if rest.contains(" tests)") || rest.contains(" test)") {
        return None;
    }
    let clean_name = strip_trailing_timing_and_skip(rest);
    (!clean_name.is_empty()).then_some((clean_name, status))
}

fn strip_trailing_timing_and_skip(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(head) = s.strip_suffix("[skipped]") {
        s = head.trim_end();
    }
    // Strip trailing ` 12ms` or ` (12 ms)` timing suffix.
    if let Some((head, tail)) = s.rsplit_once(' ') {
        let t = tail.trim_matches(|c| c == '(' || c == ')');
        if (t.ends_with("ms") || t.ends_with('s'))
            && t.trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.')
        {
            s = head.trim_end();
        }
    }
    s.to_owned()
}

fn parse_vitest_tests_summary(trimmed: &str) -> Option<(usize, usize, usize)> {
    let rest = trimmed.strip_prefix("Tests ")?.trim();
    if rest.starts_with(':') {
        return None;
    }
    parse_pipe_or_comma_counts(rest)
}

fn parse_jest_tests_summary(trimmed: &str) -> Option<(usize, usize, usize)> {
    let rest = trimmed.strip_prefix("Tests:")?.trim();
    parse_pipe_or_comma_counts(rest)
}

fn parse_pipe_or_comma_counts(rest: &str) -> Option<(usize, usize, usize)> {
    // Strip trailing `(40)` total if present.
    let without_total = match rest.rsplit_once('(') {
        Some((head, _)) => head.trim(),
        None => rest,
    };

    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut ignored = 0usize;
    let mut matched = false;

    for part in without_total.split(['|', ',']) {
        let p = part.trim();
        let mut words = p.split_whitespace();
        let Some(num) = words.next().and_then(|n| n.parse::<usize>().ok()) else {
            continue;
        };
        let Some(label) = words.next() else {
            continue;
        };
        match label {
            "passed" => {
                passed = num;
                matched = true;
            }
            "failed" => {
                failed = num;
                matched = true;
            }
            "skipped" | "todo" | "pending" => {
                ignored += num;
                matched = true;
            }
            _ => {}
        }
    }

    matched.then_some((passed, failed, ignored))
}

fn parse_duration_line(trimmed: &str) -> Option<String> {
    if let Some(rest) = trimmed.strip_prefix("Duration ") {
        let d = rest.split_whitespace().next()?.trim();
        return (!d.is_empty()).then(|| d.to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix("Time:") {
        let d = rest.trim().trim_end_matches(", estimated").trim();
        return (!d.is_empty()).then(|| d.replace(" s", "s"));
    }
    None
}

fn parse_chai_expected_received(line: &str) -> Option<(String, String)> {
    let rest = line.split_once("expected ").map(|(_, r)| r).unwrap_or(line);
    for marker in [
        " to deeply equal ",
        " to strict equal ",
        " to equal ",
        " to be ",
    ] {
        if let Some((received, expected)) = rest.split_once(marker) {
            return Some((expected.trim().to_owned(), received.trim().to_owned()));
        }
    }
    None
}

struct JsFailureBuilder {
    name: String,
    location: Option<String>,
    expected: Option<String>,
    received: Option<String>,
    message: Vec<String>,
}

impl JsFailureBuilder {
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
        if let Some(rest) = trimmed.strip_prefix("Expected:") {
            self.expected = Some(rest.trim().to_owned());
            return;
        }
        if let Some(rest) = trimmed.strip_prefix("Received:") {
            self.received = Some(rest.trim().to_owned());
            return;
        }
        if let Some((exp, recv)) = parse_chai_expected_received(trimmed) {
            if self.expected.is_none() {
                self.expected = Some(exp);
            }
            if self.received.is_none() {
                self.received = Some(recv);
            }
            self.message.push(trimmed.to_owned());
            return;
        }
        if let Some(loc) = trimmed.strip_prefix("❯ ") {
            if self.location.is_none() {
                self.location = Some(loc.trim().to_owned());
            }
            return;
        }
        if trimmed.starts_with("at ") && trimmed.contains('(') && trimmed.ends_with(')') {
            if self.location.is_none()
                && let Some((_, inner)) = trimmed.split_once('(')
            {
                self.location = Some(inner.trim_end_matches(')').to_owned());
            }
            return;
        }
        if !trimmed.starts_with("expect(") {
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

fn flush_js_failure(builder: &mut Option<JsFailureBuilder>, out: &mut Vec<TestFailure>) {
    if let Some(b) = builder.take() {
        upsert_failure(out, b.finish());
    }
}

fn upsert_failure(out: &mut Vec<TestFailure>, next: TestFailure) {
    if let Some(existing) = out.iter_mut().find(|f| f.name == next.name) {
        if existing.location.is_none() {
            existing.location = next.location;
        }
        if existing.expected.is_none() {
            existing.expected = next.expected;
        }
        if existing.received.is_none() {
            existing.received = next.received;
        }
        if !next.message.is_empty() {
            existing.message = next.message;
        }
        return;
    }
    out.push(next);
}

#[cfg(test)]
#[path = "js_test_tests.rs"]
mod js_test_tests;
