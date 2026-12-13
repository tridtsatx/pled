//! The lenient end of `edit_match`: writing a lenient match back without
//! touching what the model left unchanged ([`merge`], fragment tokens),
//! consistent re-indentation ([`IndentMap`]), double-escaped strings, and the
//! first/last-line anchored region the failure message points at.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use similar::DiffOp;

use super::edit_match::{
    Found, Hit, Line, Mismatch, Strategy, Window, ascii_twin, needle_lines, substring_hits, to_eol,
    to_lf,
};

/// Minimum middle-block similarity for the anchored region a failure names.
pub(crate) const ANCHOR_SIMILARITY: f32 = 0.5;
/// Anchor pairs scored at most; past this the needle is too generic anyway.
const MAX_ANCHOR_CANDIDATES: usize = 64;
/// Middle blocks longer than this are compared line by line, not char by char.
const MAX_CHAR_DIFF_LEN: usize = 20_000;
/// Wall-clock bound on one middle-block comparison.
const ANCHOR_DIFF_TIMEOUT: Duration = Duration::from_millis(50);
/// Wall-clock bound on the needle-vs-new_string line diff of one match.
const MERGE_DIFF_TIMEOUT: Duration = Duration::from_millis(200);
/// Compiled-size bound on a `fragment` pattern.
const FRAGMENT_REGEX_LIMIT: usize = 1 << 20;
/// Columns one tab stands for when indentation is compared across styles.
const TAB_COLS: usize = 4;

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

fn cols(indent: &str) -> usize {
    indent
        .chars()
        .map(|c| if c == '\t' { TAB_COLS } else { 1 })
        .sum()
}

/// How the needle's indentation maps onto the file's: the shallowest needle
/// line onto its file line, deeper levels scaled by the ratio the lines show
/// (2-space needle on a 4-space file), in the file's tab-or-space style.
pub(super) struct IndentMap {
    identity: bool,
    base_n: i64,
    base_f: i64,
    num: i64,
    den: i64,
    tabs: bool,
}

impl IndentMap {
    /// `None` when the mapping is not consistent for every non-blank line:
    /// then the needle has another structure (Python, YAML), not another depth.
    pub(super) fn new(needle: &[&str], file: &[&str]) -> Option<Self> {
        let pairs: Vec<(&str, &str)> = needle
            .iter()
            .zip(file)
            .filter(|(n, _)| !n.trim().is_empty())
            .map(|(n, f)| (indent_of(n), indent_of(f)))
            .collect();
        let tabs = pairs.iter().any(|(_, f)| f.contains('\t'));
        let widths: Vec<(i64, i64)> = pairs
            .iter()
            .map(|(n, f)| (cols(n) as i64, cols(f) as i64))
            .collect();
        let &(base_n, base_f) = widths.iter().min_by_key(|(n, _)| *n)?;
        let (num, den) = widths
            .iter()
            .find(|(n, _)| *n != base_n)
            .map(|(n, f)| (f - base_f, n - base_n))
            .unwrap_or((1, 1));
        let consistent = num > 0
            && widths
                .iter()
                .all(|(n, f)| (f - base_f) * den == (n - base_n) * num);
        consistent.then_some(Self {
            identity: pairs.iter().all(|(n, f)| n == f),
            base_n,
            base_f,
            num,
            den,
            tabs,
        })
    }

    /// Rows for the failure message: each non-blank needle line's file line
    /// and its indentation in the file and in the needle.
    pub(super) fn mismatch(needle: &[&str], file: &[&str], first: usize) -> Mismatch {
        Mismatch {
            rows: needle
                .iter()
                .zip(file)
                .enumerate()
                .filter(|(_, (n, _))| !n.trim().is_empty())
                .map(|(j, (n, f))| (first + j + 1, cols(indent_of(f)), cols(indent_of(n))))
                .collect(),
        }
    }

    /// `line` (from `new_string`) moved to the file's indentation.
    pub(super) fn apply<'a>(&self, line: &'a str) -> Cow<'a, str> {
        if self.identity || line.trim().is_empty() {
            return Cow::Borrowed(line);
        }
        let width = cols(indent_of(line)) as i64;
        let target = (self.base_f + (width - self.base_n) * self.num / self.den).max(0) as usize;
        let indent = if self.tabs {
            format!(
                "{}{}",
                "\t".repeat(target / TAB_COLS),
                " ".repeat(target % TAB_COLS)
            )
        } else {
            " ".repeat(target)
        };
        Cow::Owned(format!("{indent}{}", line.trim_start()))
    }
}

/// The text written over a lenient line-window match at `first`: lines the
/// model left unchanged (equal in its old_string and new_string) are the
/// file's own lines with their own line endings; only inserted or changed
/// lines come from new_string, re-indented through `map`.
pub(super) fn merge(window: &Window<'_>, first: usize, map: &IndentMap) -> String {
    let eol = if window.crlf { "\r\n" } else { "\n" };
    let (new_lines, new_trailing) = if window.new_lf.is_empty() {
        (Vec::new(), false)
    } else {
        needle_lines(window.new_lf)
    };
    let deadline = Some(Instant::now() + MERGE_DIFF_TIMEOUT);
    let ops = similar::capture_diff_slices_deadline(
        similar::Algorithm::Myers,
        window.needle,
        &new_lines,
        deadline,
    );
    let mut out: Vec<(Cow<'_, str>, Option<&str>)> = Vec::new();
    for op in ops {
        match op {
            DiffOp::Equal { old_index, len, .. } => {
                for line in &window.lines[first + old_index..first + old_index + len] {
                    let own = &window.body[line.end..line.next];
                    out.push((Cow::Borrowed(&window.body[line.start..line.end]), Some(own)));
                }
            }
            DiffOp::Delete { .. } => {}
            DiffOp::Insert {
                new_index, new_len, ..
            }
            | DiffOp::Replace {
                new_index, new_len, ..
            } => {
                for line in &new_lines[new_index..new_index + new_len] {
                    out.push((map.apply(line), None));
                }
            }
        }
    }
    let mut text = String::new();
    let last = out.len().saturating_sub(1);
    for (i, (line, own)) in out.iter().enumerate() {
        text.push_str(line);
        if i < last || new_trailing {
            text.push_str(own.filter(|e| !e.is_empty()).unwrap_or(eol));
        }
    }
    text
}

/// A token of a one-line needle: whitespace runs, quotes and dashes match
/// any of their forms; everything else matches itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Tok {
    Space,
    Quote,
    DoubleQuote,
    Dash,
    Lit(char),
}

impl Tok {
    fn pattern(self) -> Option<&'static str> {
        match self {
            Self::Space => Some(r"([^\S\n]+)"),
            Self::Quote => Some("(['\u{2018}-\u{201B}\u{2032}])"),
            Self::DoubleQuote => Some("([\"\u{201C}-\u{201F}\u{2033}])"),
            Self::Dash => Some("([-\u{2010}-\u{2015}\u{2212}])"),
            Self::Lit(_) => None,
        }
    }
}

/// Tokens of `s` with their source text; zero-width characters are dropped.
fn tokens(s: &str) -> Vec<(Tok, &str)> {
    let mut spans: Vec<(Tok, usize, usize)> = Vec::new();
    for (at, c) in s.char_indices() {
        let end = at + c.len_utf8();
        let tok = if c.is_whitespace() {
            Tok::Space
        } else {
            match (c, ascii_twin(c)) {
                (_, Some("")) => continue,
                ('\'', _) | (_, Some("'")) => Tok::Quote,
                ('"', _) | (_, Some("\"")) => Tok::DoubleQuote,
                ('-', _) | (_, Some("-")) => Tok::Dash,
                _ => Tok::Lit(c),
            }
        };
        match spans.last_mut() {
            // A whitespace run is one token.
            Some((Tok::Space, _, prev_end)) if tok == Tok::Space => *prev_end = end,
            _ => spans.push((tok, at, end)),
        }
    }
    spans
        .into_iter()
        .map(|(tok, start, end)| (tok, &s[start..end]))
        .collect()
}

/// A one-line needle found inside lines, flexible on whitespace runs (never
/// a newline), quotes and dashes. Each hit is written back character by
/// character: the parts new_string keeps come from the file, so a
/// typographic quote the model did not touch stays typographic.
pub(super) fn fragment_hits(body: &str, needle: &str, new_lf: &str) -> Vec<Hit> {
    if needle.trim() != needle || needle.is_empty() || new_lf.contains('\n') {
        return Vec::new();
    }
    let wanted = tokens(needle);
    let mut pattern = String::with_capacity(needle.len() * 2);
    let mut group = Vec::with_capacity(wanted.len());
    let mut groups = 0;
    for (tok, src) in &wanted {
        match tok.pattern() {
            Some(class) => {
                groups += 1;
                group.push(Some(groups));
                pattern.push_str(class);
            }
            None => {
                group.push(None);
                pattern.push_str(&regex::escape(src));
            }
        }
    }
    let Ok(re) = regex::RegexBuilder::new(&pattern)
        .size_limit(FRAGMENT_REGEX_LIMIT)
        .build()
    else {
        return Vec::new();
    };
    let new_toks = tokens(new_lf);
    let old_kinds: Vec<Tok> = wanted.iter().map(|(t, _)| *t).collect();
    let new_kinds: Vec<Tok> = new_toks.iter().map(|(t, _)| *t).collect();
    let deadline = Some(Instant::now() + MERGE_DIFF_TIMEOUT);
    let ops = similar::capture_diff_slices_deadline(
        similar::Algorithm::Myers,
        &old_kinds,
        &new_kinds,
        deadline,
    );
    re.captures_iter(body)
        .filter_map(|caps| {
            let whole = caps.get(0)?;
            let mut text = String::with_capacity(whole.len() + new_lf.len());
            for op in &ops {
                match *op {
                    DiffOp::Equal { old_index, len, .. } => {
                        for k in old_index..old_index + len {
                            match group[k] {
                                Some(g) => text.push_str(caps.get(g).map_or("", |m| m.as_str())),
                                None => text.push_str(wanted[k].1),
                            }
                        }
                    }
                    DiffOp::Delete { .. } => {}
                    DiffOp::Insert {
                        new_index, new_len, ..
                    }
                    | DiffOp::Replace {
                        new_index, new_len, ..
                    } => {
                        for (_, src) in &new_toks[new_index..new_index + new_len] {
                            text.push_str(src);
                        }
                    }
                }
            }
            Some(Hit {
                range: whole.range(),
                replacement: Some(text),
            })
        })
        .collect()
}

/// `\n`, `\t`, `\r`, `\"`, `\\` → the character. `\$`, `` \` ``, `\'` and
/// anything else stay as written: they mean something in shell, JS and
/// regex text, and no JSON double-escaping produces them.
pub(crate) fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(q @ ('"' | '\\')) => out.push(q),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    Cow::Owned(out)
}

/// The needle matched only once unescaped. new_string is unescaped too only
/// when it is written the same way — escape sequences and no raw newline;
/// a replacement typed plainly is used as typed.
pub(super) fn escaped(
    body: &str,
    lines: &[Line],
    needle_lf: &str,
    new_lf: &str,
    crlf: bool,
) -> Result<Option<Found>, Mismatch> {
    let unescaped = unescape(needle_lf);
    if unescaped == needle_lf {
        return Ok(None);
    }
    let unescaped = to_lf(&unescaped).into_owned();
    let new_plain = if !new_lf.contains('\n') && unescape(new_lf) != new_lf {
        to_lf(&unescape(new_lf)).into_owned()
    } else {
        new_lf.to_string()
    };
    let mut hits = substring_hits(body, &unescaped);
    if hits.is_empty() && crlf {
        hits = substring_hits(body, &to_eol(&unescaped, true));
    }
    if !hits.is_empty() {
        let replacement = to_eol(&new_plain, crlf).into_owned();
        for hit in &mut hits {
            hit.replacement = Some(replacement.clone());
        }
        return Ok(Some(Found {
            strategy: Strategy::Escapes,
            hits,
        }));
    }
    if unescaped.trim().is_empty() {
        return Ok(None);
    }
    let (needle, trailing) = needle_lines(&unescaped);
    let window = Window {
        body,
        lines,
        needle: &needle,
        trailing,
        new_lf: &new_plain,
        crlf,
    };
    window.find(&|l| Cow::Borrowed(l.trim()), Strategy::Escapes)
}

/// For the failure message only: the region of three or more lines whose
/// first and last lines match the needle's (trimmed) and whose middle is the
/// most alike, as (first line, line past the end, middle similarity).
pub(crate) fn anchored_region(
    body: &str,
    lines: &[Line],
    needle: &[&str],
) -> Option<(usize, usize, f32)> {
    let n = needle.len();
    let first = needle.first()?.trim();
    let last = needle.last()?.trim();
    if n < 3 || first.is_empty() || last.is_empty() {
        return None;
    }
    let slack = (n / 4).max(1);
    let text = |i: usize| &body[lines[i].start..lines[i].end];
    let wanted_middle: Vec<&str> = needle[1..n - 1].iter().map(|l| l.trim()).collect();
    let mut best: Option<(usize, usize, f32)> = None;
    let mut tried = 0;
    for i in 0..lines.len() {
        if text(i).trim() != first {
            continue;
        }
        let expected = i + n - 1;
        let lo = i + (n - 1).saturating_sub(slack).max(2);
        let hi = (expected + slack).min(lines.len().saturating_sub(1));
        let Some(j) = (lo..=hi)
            .filter(|&j| text(j).trim() == last)
            .min_by_key(|&j| j.abs_diff(expected))
        else {
            continue;
        };
        tried += 1;
        let middle: Vec<&str> = (i + 1..j).map(|k| text(k).trim()).collect();
        let score = similarity(&wanted_middle, &middle);
        if score >= ANCHOR_SIMILARITY && best.is_none_or(|(_, _, s)| score > s) {
            best = Some((i, j + 1, score));
        }
        if tried >= MAX_ANCHOR_CANDIDATES {
            break;
        }
    }
    best
}

/// Char-level similarity of two trimmed middle blocks (0..=1).
fn similarity(a: &[&str], b: &[&str]) -> f32 {
    let (a, b) = (a.join("\n"), b.join("\n"));
    if a == b {
        return 1.0;
    }
    let config = {
        let mut config = similar::TextDiff::configure();
        config.timeout(ANCHOR_DIFF_TIMEOUT);
        config
    };
    if a.len().max(b.len()) > MAX_CHAR_DIFF_LEN {
        config.diff_lines(&a, &b).ratio()
    } else {
        config.diff_chars(&a, &b).ratio()
    }
}
