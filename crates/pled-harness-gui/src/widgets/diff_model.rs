//! Pure diff data model, `similar`-based construction, unified hunk parsing, and split pairing.

use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

use gpui::SharedString;
use pled_harness_render::syntax::{Lang, Lexer, Token};
use similar::{ChangeTag, TextDiff};

use super::code_block::resolve_lexer;
use super::diff_inline::annotate_word_marks;
pub use super::diff_inline::{compute_word_marks, fold_context_rows};

const DEFAULT_CONTEXT_RADIUS: usize = 3;
const DIFF_TIMEOUT: Duration = Duration::from_millis(500);

/// Line classification inside a diff document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffRowKind {
    Context,
    Add,
    Remove,
}

/// Single rendered line with line numbers, lexed syntax tokens, and intra-line changed byte ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRow {
    pub kind: DiffRowKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: SharedString,
    pub tokens: Vec<Token>,
    pub word_marks: Vec<Range<usize>>,
}

/// Top-level block inside a [`DiffDocument`]: visible lines or a collapsible unchanged section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffBlock {
    Rows(Vec<DiffRow>),
    Collapsed { id: usize, rows: Vec<DiffRow> },
}

/// Input line used when building a [`DiffDocument`] from pre-computed hunks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunkLine {
    pub kind: DiffRowKind,
    pub text: String,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
}

/// Pre-computed hunk supplied to [`DiffDocument::from_hunks`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: Option<String>,
    pub old_start: usize,
    pub new_start: usize,
    pub lines: Vec<DiffHunkLine>,
}

/// Paired row slices for side-by-side split view rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitPair<'a> {
    pub left: Option<&'a DiffRow>,
    pub right: Option<&'a DiffRow>,
}

/// Summary addition/deletion line counts across a diff document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffStats {
    pub additions: usize,
    pub deletions: usize,
}

/// Parsed, lexed, folded diff representation ready for both unified and split views.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffDocument {
    pub blocks: Vec<DiffBlock>,
    pub stats: DiffStats,
    pub max_line_number: usize,
}

impl DiffDocument {
    /// Computes a line diff from `old` and `new` with default 3-line context folding.
    pub fn from_texts(old: &str, new: &str, lang: Option<Lang>, lang_hint: Option<&str>) -> Self {
        Self::from_texts_with_context(old, new, lang, lang_hint, DEFAULT_CONTEXT_RADIUS)
    }

    /// Computes a line diff from `old` and `new` with configurable `context_radius`.
    pub fn from_texts_with_context(
        old: &str,
        new: &str,
        lang: Option<Lang>,
        lang_hint: Option<&str>,
        context_radius: usize,
    ) -> Self {
        let old_norm = normalize_crlf(old);
        let new_norm = normalize_crlf(new);

        let old_tokens = lex_all_lines(&old_norm, lang, lang_hint);
        let new_tokens = lex_all_lines(&new_norm, lang, lang_hint);

        let diff = TextDiff::configure()
            .timeout(DIFF_TIMEOUT)
            .diff_lines(old_norm.as_ref(), new_norm.as_ref());

        let mut rows = Vec::new();
        for change in diff.iter_all_changes() {
            let line = change.value().strip_suffix('\n').unwrap_or(change.value());
            let old_idx = change.old_index();
            let new_idx = change.new_index();

            let (kind, tokens) = match change.tag() {
                ChangeTag::Equal => (
                    DiffRowKind::Context,
                    new_idx
                        .and_then(|ix| new_tokens.get(ix))
                        .cloned()
                        .unwrap_or_default(),
                ),
                ChangeTag::Delete => (
                    DiffRowKind::Remove,
                    old_idx
                        .and_then(|ix| old_tokens.get(ix))
                        .cloned()
                        .unwrap_or_default(),
                ),
                ChangeTag::Insert => (
                    DiffRowKind::Add,
                    new_idx
                        .and_then(|ix| new_tokens.get(ix))
                        .cloned()
                        .unwrap_or_default(),
                ),
            };

            rows.push(DiffRow {
                kind,
                old_line: old_idx.map(|ix| ix + 1),
                new_line: new_idx.map(|ix| ix + 1),
                text: SharedString::from(line.to_owned()),
                tokens,
                word_marks: Vec::new(),
            });
        }

        annotate_word_marks(&mut rows);
        let (stats, max_line_number) = compute_stats(&rows);
        let blocks = fold_context_rows(rows, context_radius);

        Self {
            blocks,
            stats,
            max_line_number,
        }
    }

    /// Builds a diff document directly from pre-computed hunks.
    pub fn from_hunks(hunks: Vec<DiffHunk>, lang: Option<Lang>, lang_hint: Option<&str>) -> Self {
        let mut blocks = Vec::new();
        let mut stats = DiffStats::default();
        let mut max_line_number = 0_usize;

        for hunk in hunks {
            // Hunks are slices with gaps between them: each starts a fresh lexer, whose start
            // state is inferred from the hunk's own side of the text.
            let mut old_lexer = hunk_lexer(&hunk, lang, lang_hint, DiffRowKind::Remove);
            let mut new_lexer = hunk_lexer(&hunk, lang, lang_hint, DiffRowKind::Add);
            let mut old_ln = hunk.old_start.max(1);
            let mut new_ln = hunk.new_start.max(1);
            let mut rows = Vec::with_capacity(hunk.lines.len());

            for line in hunk.lines {
                let text = line.text.strip_suffix('\r').unwrap_or(&line.text);
                let (old_line, new_line, tokens) = match line.kind {
                    DiffRowKind::Context => {
                        let o = line.old_line.unwrap_or(old_ln);
                        let n = line.new_line.unwrap_or(new_ln);
                        old_ln = o + 1;
                        new_ln = n + 1;
                        let toks = lex_both(&mut old_lexer, &mut new_lexer, text);
                        (Some(o), Some(n), toks)
                    }
                    DiffRowKind::Remove => {
                        stats.deletions += 1;
                        let o = line.old_line.unwrap_or(old_ln);
                        old_ln = o + 1;
                        let toks = old_lexer
                            .as_mut()
                            .map(|l| l.lex_line(text))
                            .unwrap_or_default();
                        (Some(o), None, toks)
                    }
                    DiffRowKind::Add => {
                        stats.additions += 1;
                        let n = line.new_line.unwrap_or(new_ln);
                        new_ln = n + 1;
                        let toks = new_lexer
                            .as_mut()
                            .map(|l| l.lex_line(text))
                            .unwrap_or_default();
                        (None, Some(n), toks)
                    }
                };
                if let Some(o) = old_line {
                    max_line_number = max_line_number.max(o);
                }
                if let Some(n) = new_line {
                    max_line_number = max_line_number.max(n);
                }

                rows.push(DiffRow {
                    kind: line.kind,
                    old_line,
                    new_line,
                    text: SharedString::from(text.to_owned()),
                    tokens,
                    word_marks: Vec::new(),
                });
            }

            annotate_word_marks(&mut rows);
            if !rows.is_empty() {
                blocks.push(DiffBlock::Rows(rows));
            }
        }

        Self {
            blocks,
            stats,
            max_line_number,
        }
    }

    /// Parses standard unified diff patch text (`@@ -a[,b] +c[,d] @@`) into a [`DiffDocument`].
    pub fn from_unified(patch: &str, lang: Option<Lang>, lang_hint: Option<&str>) -> Self {
        Self::from_hunks(parse_unified_hunks(patch), lang, lang_hint)
    }
}

/// Parses standard unified diff `@@` hunks into structured [`DiffHunk`] records.
pub fn parse_unified_hunks(patch: &str) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    let mut current: Option<DiffHunk> = None;

    for raw in patch.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some((old_start, new_start)) = parse_hunk_header(line) {
            if let Some(prev) = current.take() {
                hunks.push(prev);
            }
            current = Some(DiffHunk {
                header: Some(line.to_owned()),
                old_start,
                new_start,
                lines: Vec::new(),
            });
            continue;
        }

        let Some(hunk) = current.as_mut() else {
            continue;
        };

        if line.starts_with("\\ ") {
            continue;
        }
        let (kind, text) = if let Some(rest) = line.strip_prefix('+') {
            (DiffRowKind::Add, rest)
        } else if let Some(rest) = line.strip_prefix('-') {
            (DiffRowKind::Remove, rest)
        } else if let Some(rest) = line.strip_prefix(' ') {
            (DiffRowKind::Context, rest)
        } else if line.is_empty() {
            (DiffRowKind::Context, "")
        } else {
            continue;
        };

        hunk.lines.push(DiffHunkLine {
            kind,
            text: text.to_owned(),
            old_line: None,
            new_line: None,
        });
    }

    if let Some(last) = current {
        hunks.push(last);
    }

    hunks
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    let inner = line.strip_prefix("@@ ")?;
    let end = inner.find(" @@")?;
    let mut parts = inner[..end].split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

fn normalize_crlf(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// The lexer for one side of `hunk`: its context lines plus the `side` (`Remove` = old,
/// `Add` = new) lines.
fn hunk_lexer(
    hunk: &DiffHunk,
    lang: Option<Lang>,
    lang_hint: Option<&str>,
    side: DiffRowKind,
) -> Option<Lexer> {
    let mut sample = String::new();
    for line in &hunk.lines {
        if line.kind == DiffRowKind::Context || line.kind == side {
            sample.push_str(&line.text);
            sample.push('\n');
        }
    }
    resolve_lexer(lang, lang_hint, &sample)
}

fn lex_all_lines(text: &str, lang: Option<Lang>, lang_hint: Option<&str>) -> Vec<Vec<Token>> {
    let Some(mut lexer) = resolve_lexer(lang, lang_hint, text) else {
        return Vec::new();
    };
    text.split('\n').map(|line| lexer.lex_line(line)).collect()
}

fn lex_both(old_lex: &mut Option<Lexer>, new_lex: &mut Option<Lexer>, line: &str) -> Vec<Token> {
    let old_toks = old_lex.as_mut().map(|l| l.lex_line(line));
    if let Some(new_l) = new_lex.as_mut() {
        let new_toks = new_l.lex_line(line);
        if old_toks.is_none() {
            return new_toks;
        }
    }
    old_toks.unwrap_or_default()
}

fn compute_stats(rows: &[DiffRow]) -> (DiffStats, usize) {
    let mut stats = DiffStats::default();
    let mut max_ln = 0_usize;
    for row in rows {
        match row.kind {
            DiffRowKind::Add => stats.additions += 1,
            DiffRowKind::Remove => stats.deletions += 1,
            DiffRowKind::Context => {}
        }
        if let Some(o) = row.old_line {
            max_ln = max_ln.max(o);
        }
        if let Some(n) = row.new_line {
            max_ln = max_ln.max(n);
        }
    }
    (stats, max_ln)
}

/// Pairs unified diff rows into side-by-side left (old) and right (new) entries.
pub fn pair_rows_for_split<'a>(rows: &'a [DiffRow]) -> Vec<SplitPair<'a>> {
    let mut pairs = Vec::with_capacity(rows.len());
    let mut i = 0;

    while i < rows.len() {
        if rows[i].kind == DiffRowKind::Context {
            pairs.push(SplitPair {
                left: Some(&rows[i]),
                right: Some(&rows[i]),
            });
            i += 1;
            continue;
        }

        let del_start = i;
        while i < rows.len() && rows[i].kind == DiffRowKind::Remove {
            i += 1;
        }
        let add_start = i;
        while i < rows.len() && rows[i].kind == DiffRowKind::Add {
            i += 1;
        }

        let del_slice = &rows[del_start..add_start];
        let add_slice = &rows[add_start..i];
        let count = del_slice.len().max(add_slice.len());

        for k in 0..count {
            pairs.push(SplitPair {
                left: del_slice.get(k),
                right: add_slice.get(k),
            });
        }
    }

    pairs
}

#[cfg(test)]
#[path = "diff_tests.rs"]
mod diff_tests;
