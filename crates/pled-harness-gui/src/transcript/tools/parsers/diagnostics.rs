//! Parser for `cargo build`, `cargo check`, and `cargo clippy` diagnostics.

use pled_harness_i18n::t;

use super::super::ansi::contains_truncation_marker;
use super::{
    DiagnosticItem, DiagnosticLevel, DiagnosticSnippet, DiagnosticsView, SnippetLine, SnippetMark,
};

/// Parses ANSI-stripped `cargo build|check|clippy` output into [`DiagnosticsView`].
pub fn parse_cargo_diagnostics(output: &str) -> Option<DiagnosticsView> {
    let mut items: Vec<DiagnosticItem> = Vec::new();
    let mut active: Option<DiagnosticBuilder> = None;
    let mut checked_crates = 0usize;
    let mut duration: Option<String> = None;
    let mut saw_finished = false;
    let mut saw_cargo_signal = false;

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();

        if trimmed.starts_with("Checking ") || trimmed.starts_with("Compiling ") {
            checked_crates += 1;
            saw_cargo_signal = true;
            continue;
        }

        if let Some(dur) = parse_finished_duration(trimmed) {
            saw_finished = true;
            saw_cargo_signal = true;
            duration = Some(dur);
            flush_diag(&mut active, &mut items);
            continue;
        }

        if is_cargo_summary_line(trimmed) {
            saw_cargo_signal = true;
            flush_diag(&mut active, &mut items);
            continue;
        }

        if let Some((level, code, message)) = parse_diagnostic_header(raw_line) {
            saw_cargo_signal = true;
            flush_diag(&mut active, &mut items);
            active = Some(DiagnosticBuilder::new(level, code, message));
            continue;
        }

        if let Some(builder) = active.as_mut() {
            builder.push_line(raw_line);
        }
    }

    let ended_mid_diag = active.is_some();
    flush_diag(&mut active, &mut items);

    if !saw_cargo_signal && items.is_empty() {
        return None;
    }

    let error_count = items
        .iter()
        .filter(|d| d.level == DiagnosticLevel::Error)
        .count();
    let warning_count = items
        .iter()
        .filter(|d| d.level == DiagnosticLevel::Warning)
        .count();

    let note = (checked_crates > 0).then(|| {
        t!(
            "transcript-diagnostics-checked-crates",
            count = checked_crates
        )
    });

    let truncated =
        contains_truncation_marker(output) || ended_mid_diag || (!saw_finished && items.is_empty());

    Some(DiagnosticsView {
        note,
        duration,
        error_count,
        warning_count,
        truncated,
        items,
    })
}

fn parse_finished_duration(trimmed: &str) -> Option<String> {
    if !trimmed.starts_with("Finished ") {
        return None;
    }
    let (_, after) = trimmed.rsplit_once(" in ")?;
    let dur = after.trim();
    (!dur.is_empty()).then(|| dur.to_owned())
}

fn is_cargo_summary_line(trimmed: &str) -> bool {
    trimmed.starts_with("error: could not compile ")
        || trimmed.starts_with("error: aborting due to ")
        || (trimmed.starts_with("warning: ")
            && trimmed.contains(" generated ")
            && trimmed.contains("warning"))
        || (trimmed.starts_with("warning: ") && trimmed.ends_with(" emitted"))
        || trimmed.starts_with("For more information about this error, try `rustc --explain")
        || trimmed.starts_with("Some errors have detailed explanations:")
}

fn parse_diagnostic_header(raw_line: &str) -> Option<(DiagnosticLevel, Option<String>, String)> {
    // Only top-level diagnostics start at column 0 (`error` / `warning`), not indented snippet text.
    if raw_line.starts_with(char::is_whitespace) {
        return None;
    }
    let trimmed = raw_line.trim_end();
    let (level, rest) = if let Some(r) = trimmed.strip_prefix("error") {
        (DiagnosticLevel::Error, r)
    } else {
        let r = trimmed.strip_prefix("warning")?;
        (DiagnosticLevel::Warning, r)
    };

    if let Some(after_bracket) = rest.strip_prefix('[') {
        let (code, tail) = after_bracket.split_once("]:")?;
        let msg = tail.trim();
        return (!msg.is_empty()).then(|| (level, Some(code.trim().to_owned()), msg.to_owned()));
    }
    if let Some(tail) = rest.strip_prefix(':') {
        let msg = tail.trim();
        return (!msg.is_empty()).then(|| (level, None, msg.to_owned()));
    }
    None
}

struct DiagnosticBuilder {
    level: DiagnosticLevel,
    code: Option<String>,
    message: String,
    file: Option<String>,
    line: Option<usize>,
    column: Option<usize>,
    snippet_lines: Vec<SnippetLine>,
    notes: Vec<String>,
    helps: Vec<String>,
    in_snippet: bool,
}

impl DiagnosticBuilder {
    fn new(level: DiagnosticLevel, code: Option<String>, message: String) -> Self {
        Self {
            level,
            code,
            message,
            file: None,
            line: None,
            column: None,
            snippet_lines: Vec::new(),
            notes: Vec::new(),
            helps: Vec::new(),
            in_snippet: false,
        }
    }

    fn push_line(&mut self, raw_line: &str) {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            self.in_snippet = false;
            return;
        }

        if let Some(loc_raw) = trimmed.strip_prefix("--> ") {
            if self.file.is_none()
                && let Some((file, line, col)) = parse_file_line_col(loc_raw)
            {
                self.file = Some(file);
                self.line = Some(line);
                self.column = col;
            }
            self.in_snippet = true;
            return;
        }

        if let Some(help) = trimmed
            .strip_prefix("= help: ")
            .or_else(|| trimmed.strip_prefix("help: "))
        {
            if let Some(lint) = extract_clippy_url_lint(help)
                && self.code.is_none()
            {
                self.code = Some(lint);
                return;
            }
            self.helps.push(help.trim().to_owned());
            return;
        }

        if let Some(note) = trimmed
            .strip_prefix("= note: ")
            .or_else(|| trimmed.strip_prefix("note: "))
        {
            if let Some(lint) = extract_lint_from_note(note) {
                if self.code.is_none() {
                    self.code = Some(lint);
                }
                if note.contains("on by default") || note.contains("requested here") {
                    return;
                }
            }
            if let Some(lint) = extract_clippy_url_lint(note) {
                if self.code.is_none() {
                    self.code = Some(lint);
                }
                return;
            }
            self.notes.push(note.trim().to_owned());
            return;
        }

        if let Some((gutter, body)) = split_snippet_gutter(raw_line) {
            self.in_snippet = true;
            if let Ok(line_no) = gutter.parse::<usize>() {
                self.snippet_lines.push(SnippetLine {
                    line_number: Some(line_no),
                    text: body.to_owned(),
                    marks: Vec::new(),
                });
            } else if gutter.is_empty()
                && let Some(mark) = parse_underline_mark(body)
                && let Some(last_line) = self.snippet_lines.last_mut()
            {
                last_line.marks.push(mark);
            }
            return;
        }

        if self.in_snippet && trimmed == "..." {
            self.snippet_lines.push(SnippetLine {
                line_number: None,
                text: "...".to_owned(),
                marks: Vec::new(),
            });
        }
    }

    fn finish(self) -> DiagnosticItem {
        let snippet = (!self.snippet_lines.is_empty()).then_some(DiagnosticSnippet {
            lines: self.snippet_lines,
        });
        DiagnosticItem {
            level: self.level,
            code: self.code,
            message: self.message,
            file: self.file,
            line: self.line,
            column: self.column,
            snippet,
            notes: self.notes,
            helps: self.helps,
        }
    }
}

fn flush_diag(builder: &mut Option<DiagnosticBuilder>, out: &mut Vec<DiagnosticItem>) {
    if let Some(b) = builder.take() {
        out.push(b.finish());
    }
}

fn parse_file_line_col(loc: &str) -> Option<(String, usize, Option<usize>)> {
    let trimmed = loc.trim();
    let parts: Vec<&str> = trimmed.rsplitn(3, ':').collect();
    match parts.as_slice() {
        [col_str, line_str, file]
            if col_str.chars().all(|c| c.is_ascii_digit())
                && line_str.chars().all(|c| c.is_ascii_digit()) =>
        {
            let line = line_str.parse::<usize>().ok()?;
            let col = col_str.parse::<usize>().ok()?;
            Some(((*file).to_owned(), line, Some(col)))
        }
        [line_str, file] if line_str.chars().all(|c| c.is_ascii_digit()) => {
            let line = line_str.parse::<usize>().ok()?;
            Some(((*file).to_owned(), line, None))
        }
        _ => None,
    }
}

fn split_snippet_gutter(raw_line: &str) -> Option<(&str, &str)> {
    let (left, right) = raw_line.split_once('|')?;
    let gutter = left.trim();
    if !gutter.is_empty() && !gutter.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let body = right.strip_prefix(' ').unwrap_or(right);
    Some((gutter, body))
}

fn parse_underline_mark(body: &str) -> Option<SnippetMark> {
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    let start_idx = chars.iter().position(|(_, ch)| *ch == '^' || *ch == '-')?;
    let marker = chars[start_idx].1;

    let mut end_idx = start_idx + 1;
    while end_idx < chars.len() && chars[end_idx].1 == marker {
        end_idx += 1;
    }

    let label_byte = if end_idx < chars.len() {
        chars[end_idx].0
    } else {
        body.len()
    };
    let label_raw = body[label_byte..].trim();
    let label = (!label_raw.is_empty()).then(|| label_raw.to_owned());

    Some(SnippetMark {
        from_col: start_idx,
        to_col: end_idx,
        label,
        is_primary: marker == '^',
    })
}

fn extract_lint_from_note(note: &str) -> Option<String> {
    for prefix in ["#[warn(", "#[deny(", "#[forbid("] {
        if let Some((_, rest)) = note.split_once(prefix)
            && let Some((lint, _)) = rest.split_once(")]")
        {
            let cleaned = lint.trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_owned());
            }
        }
    }
    None
}

fn extract_clippy_url_lint(text: &str) -> Option<String> {
    let (_, after) = text.split_once("rust-clippy/")?;
    let (_, lint) = after.split_once('#')?;
    let name = lint.split_whitespace().next()?.trim();
    (!name.is_empty()).then(|| format!("clippy::{name}"))
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod diagnostics_tests;
