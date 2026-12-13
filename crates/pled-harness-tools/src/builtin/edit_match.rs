//! Locating `old_string` in a file: exact first, then progressively lenient.
//!
//! Weak models miss exact matches on indentation, trailing spaces, CRLF,
//! tabs vs spaces, typographic punctuation and double-escaped strings, and
//! then fall back to `sed -i`. Each strategy below forgives one more kind of
//! difference; the first one that finds anything decides, and the caller
//! accepts its result only when it is unique (or `replace_all`/`occurrence`
//! says which). Ideas from opencode's replacer chain and codex's
//! `seek_sequence`; the code is ours.
//!
//! Order (cheap and safe → looser):
//! 1. `exact` — byte-for-byte substring.
//! 2. `line-endings` — the needle re-encoded with the file's line endings.
//! 3. `trailing-whitespace` — whole lines, trailing blanks ignored.
//! 4. `indentation` — whole lines, leading/trailing blanks ignored, provided
//!    the needle's indentation maps onto the file's consistently (same
//!    structure, other depth or unit); otherwise a [`Mismatch`].
//! 5. `normalized` — as 4, plus whitespace runs collapsed and typographic
//!    quotes, dashes and odd spaces read as ASCII.
//! 6. `fragment` — a one-line needle inside a line, with flexible whitespace
//!    and punctuation.
//! 7. `escapes` — the needle had `\n`, `\t`, `\"`, `\\` written as escape
//!    sequences; unescaped, then 1 and 4 again.
//!
//! 5 and 6 are [`Leniency::loose`]: off when the file changed since the
//! agent last saw it. Every lenient match writes back the lines (or, for a
//! fragment, the characters) the model left unchanged exactly as the file has
//! them; only what the model changed comes from `new_string`, re-indented
//! (`edit_fuzzy::merge`). A block that only matches by its first and last
//! lines is never applied — it only points the failure message at the region.

use std::borrow::Cow;
use std::ops::Range;

use super::edit_fuzzy::{IndentMap, escaped, fragment_hits, merge};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Strategy {
    Exact,
    LineEndings,
    TrailingWhitespace,
    Indentation,
    Normalized,
    Fragment,
    Escapes,
}

impl Strategy {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::LineEndings => "line-endings",
            Self::TrailingWhitespace => "trailing-whitespace",
            Self::Indentation => "indentation",
            Self::Normalized => "normalized",
            Self::Fragment => "fragment",
            Self::Escapes => "escapes",
        }
    }

    /// What the model should know about a lenient match, if anything.
    pub(crate) fn note(self) -> Option<&'static str> {
        match self {
            Self::Exact | Self::LineEndings | Self::TrailingWhitespace => None,
            Self::Indentation => {
                Some("indentation differed; your changed lines were re-indented to match")
            }
            Self::Normalized => Some(
                "whitespace or typographic punctuation differed; lines you left unchanged kept \
                 the file's text",
            ),
            Self::Fragment => Some(
                "whitespace or punctuation inside the line differed; the parts you left \
                 unchanged kept the file's text",
            ),
            Self::Escapes => Some(
                "old_string had escape sequences (\\n, \\t, \\\", \\\\) where the file has the \
                 characters; it was unescaped",
            ),
        }
    }
}

/// One place to replace. `replacement` overrides the caller's text when the
/// strategy had to adapt it (merged with the file's text, unescaped).
#[derive(Debug)]
pub(crate) struct Hit {
    pub range: Range<usize>,
    pub replacement: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Found {
    pub strategy: Strategy,
    pub hits: Vec<Hit>,
}

/// The needle's lines match a region only with indentation ignored, and the
/// indentation does not map consistently: per non-blank line, the 1-based
/// file line and its indentation in columns in the file and in the needle.
#[derive(Debug)]
pub(crate) struct Mismatch {
    pub rows: Vec<(usize, usize, usize)>,
}

/// Which strategies may run.
#[derive(Clone, Copy)]
pub(crate) struct Leniency {
    /// Strategies 3–7.
    pub fuzzy: bool,
    /// Strategies 5 and 6.
    pub loose: bool,
}

/// A line of the file: text `start..end` (line ending excluded), next line at `next`.
#[derive(Clone, Copy)]
pub(crate) struct Line {
    pub start: usize,
    pub end: usize,
    pub next: usize,
}

pub(crate) fn line_map(body: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, _) in body.match_indices('\n') {
        let end = if body[..at].ends_with('\r') {
            at - 1
        } else {
            at
        };
        lines.push(Line {
            start,
            end,
            next: at + 1,
        });
        start = at + 1;
    }
    if start < body.len() {
        lines.push(Line {
            start,
            end: body.len(),
            next: body.len(),
        });
    }
    lines
}

/// `\r\n` → `\n`.
pub(crate) fn to_lf(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// LF text re-encoded with the file's line ending.
pub(crate) fn to_eol(text_lf: &str, crlf: bool) -> Cow<'_, str> {
    if crlf && text_lf.contains('\n') {
        Cow::Owned(text_lf.replace('\n', "\r\n"))
    } else {
        Cow::Borrowed(text_lf)
    }
}

/// Lines of an LF needle, without the empty piece a final `\n` leaves, and
/// whether that final `\n` was there.
pub(crate) fn needle_lines(needle_lf: &str) -> (Vec<&str>, bool) {
    let trailing = needle_lf.ends_with('\n');
    let body = if trailing {
        &needle_lf[..needle_lf.len() - 1]
    } else {
        needle_lf
    };
    (body.split('\n').collect(), trailing)
}

/// Find `needle` in `body` (BOM already stripped). `new_lf` is the
/// replacement with LF line endings; adapted replacements come back in the
/// file's line endings (`crlf`).
pub(crate) fn find(
    body: &str,
    needle: &str,
    new_lf: &str,
    crlf: bool,
    leniency: Leniency,
) -> Result<Option<Found>, Mismatch> {
    let plain = |strategy, hits: Vec<Hit>| (!hits.is_empty()).then_some(Found { strategy, hits });
    if let Some(found) = plain(Strategy::Exact, substring_hits(body, needle)) {
        return Ok(Some(found));
    }
    let needle_lf = to_lf(needle);
    let encoded = to_eol(&needle_lf, crlf);
    if encoded != needle
        && let Some(found) = plain(Strategy::LineEndings, substring_hits(body, &encoded))
    {
        return Ok(Some(found));
    }
    if !leniency.fuzzy || needle.trim().is_empty() {
        return Ok(None);
    }

    let lines = line_map(body);
    let (needle_rows, trailing) = needle_lines(&needle_lf);
    let window = Window {
        body,
        lines: &lines,
        needle: &needle_rows,
        trailing,
        new_lf,
        crlf,
    };

    if let Some(found) = window.find(
        &|l| Cow::Borrowed(l.trim_end()),
        Strategy::TrailingWhitespace,
    )? {
        return Ok(Some(found));
    }
    if let Some(found) = window.find(&|l| Cow::Borrowed(l.trim()), Strategy::Indentation)? {
        return Ok(Some(found));
    }
    if leniency.loose {
        if let Some(found) = window.find(&normalize_line, Strategy::Normalized)? {
            return Ok(Some(found));
        }
        if needle_rows.len() == 1
            && !trailing
            && let Some(found) = plain(
                Strategy::Fragment,
                fragment_hits(body, needle_rows[0], new_lf),
            )
        {
            return Ok(Some(found));
        }
    }
    escaped(body, &lines, &needle_lf, new_lf, crlf)
}

/// A needle split into lines, matched line by line against the file.
pub(super) struct Window<'a> {
    pub body: &'a str,
    pub lines: &'a [Line],
    pub needle: &'a [&'a str],
    pub trailing: bool,
    pub new_lf: &'a str,
    pub crlf: bool,
}

impl Window<'_> {
    /// Windows equal to the needle under `norm`, each with the merged
    /// replacement; windows whose indentation does not map are dropped, and
    /// if that leaves none, the first one's indentation is the answer.
    pub(super) fn find(
        &self,
        norm: &dyn Fn(&str) -> Cow<'_, str>,
        strategy: Strategy,
    ) -> Result<Option<Found>, Mismatch> {
        let n = self.needle.len();
        let firsts = line_windows(self.body, self.lines, self.needle, norm);
        let mut hits = Vec::with_capacity(firsts.len());
        let mut mismatch = None;
        for first in firsts {
            let file = file_lines(self.body, self.lines, first, n);
            match IndentMap::new(self.needle, &file) {
                Some(map) => hits.push(Hit {
                    range: window_range(self.lines, first, n, self.trailing),
                    replacement: Some(merge(self, first, &map)),
                }),
                None => {
                    mismatch.get_or_insert_with(|| IndentMap::mismatch(self.needle, &file, first));
                }
            }
        }
        match (hits.is_empty(), mismatch) {
            (false, _) => Ok(Some(Found { strategy, hits })),
            (true, Some(mismatch)) => Err(mismatch),
            (true, None) => Ok(None),
        }
    }
}

pub(super) fn substring_hits(body: &str, needle: &str) -> Vec<Hit> {
    if needle.is_empty() {
        return Vec::new();
    }
    body.match_indices(needle)
        .map(|(at, _)| Hit {
            range: at..at + needle.len(),
            replacement: None,
        })
        .collect()
}

/// First lines of non-overlapping windows whose lines equal the needle's
/// under `norm`.
pub(super) fn line_windows(
    body: &str,
    lines: &[Line],
    needle: &[&str],
    norm: &dyn Fn(&str) -> Cow<'_, str>,
) -> Vec<usize> {
    let n = needle.len();
    if n == 0 || n > lines.len() {
        return Vec::new();
    }
    let wanted: Vec<Cow<'_, str>> = needle.iter().map(|l| norm(l)).collect();
    let text = |i: usize| &body[lines[i].start..lines[i].end];
    let mut found = Vec::new();
    let mut i = 0;
    while i + n <= lines.len() {
        if norm(text(i)) == wanted[0] && (1..n).all(|j| norm(text(i + j)) == wanted[j]) {
            found.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    found
}

pub(super) fn window_range(lines: &[Line], first: usize, n: usize, trailing: bool) -> Range<usize> {
    let last = &lines[first + n - 1];
    lines[first].start..if trailing { last.next } else { last.end }
}

pub(super) fn file_lines<'a>(
    body: &'a str,
    lines: &[Line],
    first: usize,
    n: usize,
) -> Vec<&'a str> {
    lines[first..first + n]
        .iter()
        .map(|l| &body[l.start..l.end])
        .collect()
}

/// Trimmed, whitespace runs collapsed to one space, typographic punctuation
/// and odd spaces read as ASCII, zero-width characters dropped.
pub(crate) fn normalize_line(line: &str) -> Cow<'_, str> {
    let trimmed = line.trim();
    let plain = trimmed.is_ascii()
        && !trimmed
            .as_bytes()
            .windows(2)
            .any(|w| w[0].is_ascii_whitespace() && w[1].is_ascii_whitespace())
        && !trimmed.contains('\t');
    if plain {
        return Cow::Borrowed(trimmed);
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut in_space = false;
    for c in trimmed.chars() {
        if c.is_whitespace() {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
            continue;
        }
        in_space = false;
        match ascii_twin(c) {
            Some(twin) => out.push_str(twin),
            None => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// The ASCII a typographic character stands for; `""` drops it.
pub(super) fn ascii_twin(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{2010}'..='\u{2015}' | '\u{2212}' => "-",
        '\u{2018}'..='\u{201B}' | '\u{2032}' => "'",
        '\u{201C}'..='\u{201F}' | '\u{2033}' => "\"",
        '\u{2026}' => "...",
        '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' => "",
        _ => return None,
    })
}

#[cfg(test)]
#[path = "edit_match_tests.rs"]
mod edit_match_tests;
