//! The per-file part of `grep`: matching lines and printing them with context.

use crate::UtilError;
use crate::io::{logical_lines, strip_bom};
use crate::re::{Re, next_boundary};

/// Any of several patterns, optionally as whole words.
pub(crate) struct Matcher {
    res: Vec<Re>,
    word: bool,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Matcher {
    pub(crate) fn new(res: Vec<Re>, word: bool) -> Self {
        Self { res, word }
    }

    /// The earliest match at or after `pos` over all patterns (the longest on a tie).
    fn find_any(&self, line: &str, pos: usize) -> Result<Option<(usize, usize)>, UtilError> {
        let mut best: Option<(usize, usize)> = None;
        for re in &self.res {
            if let Some((s, e)) = re.find_at(line, pos)?
                && best.is_none_or(|(bs, be)| s < bs || (s == bs && e > be))
            {
                best = Some((s, e));
            }
        }
        Ok(best)
    }

    /// The next match from `pos` that satisfies `-w` when it is on.
    pub(crate) fn next_hit(
        &self,
        line: &str,
        mut pos: usize,
    ) -> Result<Option<(usize, usize)>, UtilError> {
        while pos <= line.len() {
            let Some((s, e)) = self.find_any(line, pos)? else {
                return Ok(None);
            };
            if !self.word {
                return Ok(Some((s, e)));
            }
            let before = line[..s].chars().next_back();
            let after = line[e..].chars().next();
            if !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char) {
                return Ok(Some((s, e)));
            }
            pos = next_boundary(line, s);
        }
        Ok(None)
    }

    pub(crate) fn is_match(&self, line: &str) -> Result<bool, UtilError> {
        if !self.word && self.res.len() == 1 {
            return self.res[0].is_match(line);
        }
        Ok(self.next_hit(line, 0)?.is_some())
    }
}

pub(crate) struct ScanOpts {
    pub matcher: Matcher,
    pub invert: bool,
    pub line_numbers: bool,
    pub only_matching: bool,
    pub max_count: Option<usize>,
    pub before: usize,
    pub after: usize,
    /// Printed between non-adjacent context groups; `None` for `--no-group-separator`.
    pub group_sep: Option<String>,
    /// Print lines; false when only the count of hits matters (`-c`, `-l`, `-L`, `-q`).
    pub emit: bool,
}

fn push_line(
    out: &mut String,
    opts: &ScanOpts,
    prefix: &str,
    number: usize,
    sep: char,
    text: &str,
) {
    out.push_str(prefix);
    if !prefix.is_empty() {
        // The prefix is the file name; its separator follows the line kind.
        out.push(sep);
    }
    if opts.line_numbers {
        out.push_str(&format!("{number}{sep}"));
    }
    out.push_str(text);
    out.push('\n');
}

/// Scan one file's text; matching and context lines go to `out`. Returns how many lines
/// were selected. `printed_any` tracks whether an earlier group exists (for the `--`
/// separator, also across files).
pub(crate) fn scan(
    opts: &ScanOpts,
    name: &str,
    show_names: bool,
    text: &str,
    printed_any: &mut bool,
    out: &mut String,
) -> Result<usize, UtilError> {
    let lines = logical_lines(strip_bom(text));
    let prefix = if show_names { name } else { "" };
    let context = opts.emit && !opts.only_matching && (opts.before > 0 || opts.after > 0);
    let mut hits = 0usize;
    let mut printed_end: Option<usize> = None;
    let mut after_left = 0usize;
    for (i, line) in lines.iter().enumerate() {
        if opts.max_count.is_some_and(|max| hits >= max) {
            if context && after_left > 0 {
                after_left -= 1;
                push_line(out, opts, prefix, i + 1, '-', line);
                continue;
            }
            break;
        }
        if opts.matcher.is_match(line)? == opts.invert {
            if context && after_left > 0 {
                after_left -= 1;
                printed_end = Some(i + 1);
                push_line(out, opts, prefix, i + 1, '-', line);
            }
            continue;
        }
        hits += 1;
        if !opts.emit {
            continue;
        }
        if opts.only_matching {
            if !opts.invert {
                let mut pos = 0;
                while let Some((s, e)) = opts.matcher.next_hit(line, pos)? {
                    if e > s {
                        push_line(out, opts, prefix, i + 1, ':', &line[s..e]);
                    }
                    pos = if e > s { e } else { next_boundary(line, e) };
                    if pos > line.len() {
                        break;
                    }
                }
            }
            continue;
        }
        if context {
            let first = printed_end.unwrap_or(0).max(i.saturating_sub(opts.before));
            let gap = match printed_end {
                Some(end) => first > end,
                None => *printed_any,
            };
            if gap && let Some(sep) = &opts.group_sep {
                out.push_str(sep);
                out.push('\n');
            }
            for (j, before) in lines.iter().enumerate().take(i).skip(first) {
                push_line(out, opts, prefix, j + 1, '-', before);
            }
        }
        push_line(out, opts, prefix, i + 1, ':', line);
        printed_end = Some(i + 1);
        *printed_any = true;
        after_left = opts.after;
    }
    Ok(hits)
}
