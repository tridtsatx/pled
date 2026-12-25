//! Model-facing shell output compaction: strips terminal noise and collapses
//! repetitive build/test chatter, so a long command costs the context a few
//! lines instead of thousands. Errors, warnings, failures and summaries are
//! never dropped.

use pled_harness_types::strip_ansi;

/// Identical non-empty lines in a row are folded once the run reaches this length.
const MIN_REPEAT_RUN: usize = 5;
/// Compaction of progress/test chatter only starts for outputs longer than this.
const LONG_OUTPUT_LINES: usize = 40;
const MIN_PROGRESS_RUN: usize = 6;
const MIN_PASSING_RUN: usize = 15;
/// Passing test lines kept at each end of a collapsed run.
const PASSING_KEEP_EDGE: usize = 2;

const PROGRESS_PREFIXES: &[&str] = &[
    "Compiling",
    "Downloading",
    "Downloaded",
    "Fetching",
    "Checking",
    "Fresh",
    "Locking",
    "Adding",
    "Updating",
    "Unpacking",
    "Installing",
    "Building",
    "Resolving",
];

/// Markers that make a progress-looking line worth keeping.
const IMPORTANT_MARKERS: &[&str] = &["error", "warning", "failed", "panicked", "finished"];

/// Compacts raw shell output for the model. Pure; the trailing newline, if any, is kept.
pub fn compact_shell_output(raw: &str) -> String {
    let clean = strip_ansi(raw);
    let had_newline = clean.ends_with('\n');
    let mut lines: Vec<String> = clean
        .lines()
        .map(|line| line.trim_end().to_owned())
        .collect();

    lines = collapse_blank_runs(lines);
    lines = collapse_repeats(lines);
    if lines.len() > LONG_OUTPUT_LINES {
        lines = collapse_progress(lines);
        lines = collapse_passing_tests(lines);
    }

    let mut out = lines.join("\n");
    if had_newline && !out.is_empty() {
        out.push('\n');
    }
    out
}

fn collapse_blank_runs(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        if line.is_empty() && out.last().is_some_and(String::is_empty) {
            continue;
        }
        out.push(line);
    }
    out
}

/// Length of the run of lines satisfying `pred` that starts at `from`.
fn run_len(lines: &[String], from: usize, pred: impl Fn(&str) -> bool) -> usize {
    lines[from..].iter().take_while(|l| pred(l)).count()
}

fn collapse_repeats(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        let run = if line.is_empty() {
            1
        } else {
            run_len(&lines, i, |l| l == line)
        };
        if run >= MIN_REPEAT_RUN {
            out.push(line.clone());
            out.push(format!("[... repeated {} more times ...]", run - 1));
        } else {
            out.extend(lines[i..i + run].iter().cloned());
        }
        i += run;
    }
    out
}

fn collapse_progress(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let run = run_len(&lines, i, is_progress_line);
        if run >= MIN_PROGRESS_RUN {
            out.push(format!("[... {run} build/install lines omitted ...]"));
            i += run;
        } else {
            let step = run.max(1);
            out.extend(lines[i..i + step].iter().cloned());
            i += step;
        }
    }
    out
}

fn collapse_passing_tests(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let run = run_len(&lines, i, is_passing_test_line);
        if run >= MIN_PASSING_RUN {
            let omitted = run - 2 * PASSING_KEEP_EDGE;
            out.extend(lines[i..i + PASSING_KEEP_EDGE].iter().cloned());
            out.push(format!("[... {omitted} passing tests omitted ...]"));
            out.extend(lines[i + run - PASSING_KEEP_EDGE..i + run].iter().cloned());
            i += run;
        } else {
            let step = run.max(1);
            out.extend(lines[i..i + step].iter().cloned());
            i += step;
        }
    }
    out
}

/// True when `marker` occurs in `lower` not glued to a preceding word character
/// (`thiserror` is a crate name, `error:` is a diagnostic).
fn has_marker(lower: &str, marker: &str) -> bool {
    lower.match_indices(marker).any(|(at, _)| {
        lower[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '-'))
    })
}

fn is_progress_line(line: &str) -> bool {
    let trimmed = line.trim();
    let Some(first) = trimmed.split_whitespace().next() else {
        return false;
    };
    if !PROGRESS_PREFIXES.contains(&first) {
        return false;
    }
    let lower = trimmed.to_lowercase();
    !IMPORTANT_MARKERS.iter().any(|m| has_marker(&lower, m))
}

fn is_passing_test_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.starts_with("test ") {
        // `test a::b ... ok`; `... FAILED` / `... ignored` / `... bench:` never match.
        return trimmed.ends_with(" ... ok");
    }
    if trimmed.starts_with("PASS ") || trimmed.starts_with("✓ ") {
        let lower = trimmed.to_lowercase();
        return !lower.contains("fail") && !lower.contains("error");
    }
    false
}

#[cfg(test)]
#[path = "bash_compact_tests.rs"]
mod bash_compact_tests;
