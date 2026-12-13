//! Failures that teach: where `old_string` almost is and how it differs, or
//! where each of several matches sits. A bare "not found" sends weak models
//! to `sed`; a pointer to lines 40-46 with the differing line shown lets them
//! fix the call instead. Every message here is capped. The file's text is
//! quoted freely: `edit` asks the secret-read question before it loads a
//! credential or secret file (`helpers::ask_secret_read`), and a glob-wide
//! replace never loads one.

use std::collections::HashMap;
use std::fmt::Write as _;

use super::edit_fuzzy::anchored_region;
use super::edit_match::{Hit, Mismatch, Strategy, line_map, needle_lines, to_lf};

/// Occurrence line numbers listed before "… and N more".
const MAX_LISTED: usize = 20;
/// Rows of the closest-region comparison.
const MAX_DIFF_ROWS: usize = 30;
/// Characters of one quoted line.
const MAX_ROW_CHARS: usize = 160;
/// Lowest bigram similarity worth calling a line "close".
const MIN_LINE_SIMILARITY: f32 = 0.5;

/// 1-based line numbers of byte `offsets` (ascending) in `body`.
pub(crate) fn line_numbers(body: &str, offsets: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut line = 1;
    let mut at = 0;
    offsets
        .map(|offset| {
            line += body.as_bytes()[at..offset]
                .iter()
                .filter(|b| **b == b'\n')
                .count();
            at = offset;
            line
        })
        .collect()
}

fn list_lines(lines: &[usize], total: usize) -> String {
    let mut out = lines
        .iter()
        .take(MAX_LISTED)
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if total > MAX_LISTED {
        let _ = write!(out, " … and {} more", total - MAX_LISTED);
    }
    out
}

/// `what` (`old_string` / `pattern`) matched several places and nothing said which.
pub(crate) fn ambiguous(
    what: &str,
    rel: &str,
    strategy: Option<Strategy>,
    body: &str,
    hits: &[Hit],
) -> String {
    let lines = line_numbers(body, hits.iter().take(MAX_LISTED).map(|h| h.range.start));
    let via = match strategy {
        Some(Strategy::Exact) | None => String::new(),
        Some(s) => format!(" (by {} matching)", s.label()),
    };
    format!(
        "{what} matches {} places in {rel}{via}, at lines {}. Add surrounding lines to make it \
         unique, set replace_all to change every one, or pass occurrence (1-based, in file \
         order) to pick one.",
        hits.len(),
        list_lines(&lines, hits.len())
    )
}

/// `occurrence` points past the last match.
pub(crate) fn past_last(
    what: &str,
    rel: &str,
    occurrence: usize,
    body: &str,
    hits: &[Hit],
) -> String {
    let lines = line_numbers(body, hits.iter().take(MAX_LISTED).map(|h| h.range.start));
    format!(
        "occurrence {occurrence} is past the last of the {} match(es) of {what} in {rel} \
         (lines {}).",
        hits.len(),
        list_lines(&lines, hits.len())
    )
}

/// `old_string` is nowhere in `body`, even leniently: name the closest region
/// and show how it differs. `stale`: the loose strategies were off because the
/// agent has not seen the file as it is now.
pub(crate) fn not_found(rel: &str, body: &str, needle: &str, stale: bool) -> String {
    let needle_lf = to_lf(needle);
    let (needle, _) = needle_lines(&needle_lf);
    let mut out = format!("old_string not found in {rel}, exactly or leniently.");
    if stale {
        let _ = write!(
            out,
            " You have not seen {rel} as it is now, so only exact, line-ending, whitespace \
             and indentation matching were tried; read it again."
        );
    }
    match closest(body, &needle) {
        Some((start, end, why)) => {
            let _ = write!(
                out,
                " {why} How it differs (- file as it is, + your old_string):\n{}",
                compare(body, start, end, &needle)
            );
        }
        None => out.push_str(
            " No line of it resembles a line of the file; read the file for its current text.",
        ),
    }
    out
}

/// The needle's lines are all there, but its indentation would put them in
/// another structure (a line inside a block in one, outside it in the other).
pub(crate) fn indentation_mismatch(rel: &str, mismatch: &Mismatch) -> String {
    let rows: Vec<String> = mismatch
        .rows
        .iter()
        .take(MAX_DIFF_ROWS)
        .map(|(line, file, yours)| format!("  line {line}: {file} in the file, {yours} in yours"))
        .collect();
    format!(
        "old_string matches {rel} only with indentation ignored, and its indentation does not \
         map onto the file's line for line (columns of leading whitespace):\n{}\nCopy the \
         lines with the file's indentation; a different relative indentation means a different \
         structure.",
        rows.join("\n")
    )
}

/// A needle line that says something: long enough and not just punctuation.
fn informative(line: &str) -> bool {
    line.len() >= 3 && line.chars().any(char::is_alphanumeric)
}

/// The file region most like `needle` as (first line, line past the end), and
/// a sentence saying why.
fn closest(body: &str, needle: &[&str]) -> Option<(usize, usize, String)> {
    let lines = line_map(body);
    if let Some((start, end, score)) = anchored_region(body, &lines, needle) {
        return Some((
            start,
            end,
            format!(
                "Closest region: lines {}-{end}, whose first and last lines match yours and \
                 whose middle is {:.0}% alike.",
                start + 1,
                score * 100.0
            ),
        ));
    }
    let text = |i: usize| body[lines[i].start..lines[i].end].trim();
    // Votes: every file line equal (trimmed) to an informative needle line j
    // votes for the window starting j lines above it.
    let mut wanted: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, line) in needle.iter().enumerate() {
        let line = line.trim();
        if informative(line) {
            wanted.entry(line).or_default().push(j);
        }
    }
    let mut votes: HashMap<usize, usize> = HashMap::new();
    for i in 0..lines.len() {
        if let Some(js) = wanted.get(text(i)) {
            for &j in js.iter().filter(|&&j| j <= i) {
                *votes.entry(i - j).or_default() += 1;
            }
        }
    }
    if let Some((&start, _)) = votes.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) {
        let end = (start + needle.len()).min(lines.len());
        let same = (start..end)
            .zip(needle)
            .filter(|(i, line)| text(*i) == line.trim())
            .count();
        return Some((
            start,
            end,
            format!(
                "Closest region: lines {}-{end}, where {same} of your {} lines match ignoring \
                 indentation.",
                start + 1,
                needle.len()
            ),
        ));
    }
    // No line matched even trimmed: the needle's most telling line, compared
    // by character pairs with every file line of a similar length.
    let (j, probe) = needle
        .iter()
        .map(|l| l.trim())
        .enumerate()
        .filter(|(_, l)| informative(l))
        .max_by_key(|(_, l)| l.len())?;
    let mut pairs = BigramCounts::of(probe);
    let mut best: Option<(usize, f32)> = None;
    for i in 0..lines.len() {
        let line = text(i);
        if line.len() * 2 < probe.len() || line.len() > probe.len() * 2 {
            continue;
        }
        let score = pairs.dice(line);
        if score >= MIN_LINE_SIMILARITY && best.is_none_or(|(_, s)| score > s) {
            best = Some((i, score));
        }
    }
    let (i, score) = best?;
    let start = i.saturating_sub(j);
    Some((
        start,
        (start + needle.len()).min(lines.len()),
        format!(
            "The line most like `{}` is line {} ({:.0}% similar).",
            clip(probe),
            i + 1,
            score * 100.0
        ),
    ))
}

fn region_text(body: &str, start: usize, end: usize) -> String {
    line_map(body)[start..end]
        .iter()
        .map(|l| format!("{}\n", &body[l.start..l.end]))
        .collect()
}

/// Line diff of the file region `start..end` against the needle, bounded
/// like every diff here: a huge, wholly different needle must not stall the
/// failure it is explaining.
fn region_diff<'a>(region: &'a str, wanted: &'a str) -> similar::TextDiff<'a, 'a, 'a, str> {
    similar::TextDiff::configure()
        .timeout(pled_harness_render::DIFF_TIMEOUT)
        .diff_lines(region, wanted)
}

/// The region against the needle, numbered with file lines, capped.
fn compare(body: &str, start: usize, end: usize, needle: &[&str]) -> String {
    let region = region_text(body, start, end);
    let wanted: String = needle.iter().map(|l| format!("{l}\n")).collect();
    let diff = region_diff(&region, &wanted);
    let mut out = String::new();
    let mut rows = 0;
    // Only the differing lines and two of context around each: a long equal
    // prefix must not use up the rows before the difference shows.
    'groups: for (g, group) in diff.grouped_ops(2).iter().enumerate() {
        if g > 0 {
            out.push_str("  …\n");
        }
        for op in group {
            for change in diff.iter_changes(op) {
                if rows == MAX_DIFF_ROWS {
                    out.push_str("  … (comparison cut)\n");
                    break 'groups;
                }
                rows += 1;
                let text = clip(change.value().trim_end_matches(['\n', '\r']));
                let line = change.old_index().map(|i| start + i + 1);
                let _ = match (change.tag(), line) {
                    (similar::ChangeTag::Insert, _) | (_, None) => {
                        writeln!(out, "+       | {text}")
                    }
                    (similar::ChangeTag::Equal, Some(n)) => writeln!(out, "  {n:>5} | {text}"),
                    (similar::ChangeTag::Delete, Some(n)) => writeln!(out, "- {n:>5} | {text}"),
                };
            }
        }
    }
    out
}

fn clip(line: &str) -> String {
    if line.chars().count() <= MAX_ROW_CHARS {
        return line.to_string();
    }
    let mut cut: String = line.chars().take(MAX_ROW_CHARS).collect();
    cut.push('…');
    cut
}

/// Character-pair counts of the probe line, hashed into a fixed table: a
/// file line is scored in one pass with no allocation or sort, which keeps
/// the fallback scan of an 8 MB file in the tens of milliseconds.
struct BigramCounts {
    table: Vec<u16>,
    total: usize,
    touched: Vec<usize>,
}

impl BigramCounts {
    const SLOTS: usize = 4096;

    fn slot(a: char, b: char) -> usize {
        ((a as usize).wrapping_mul(31) ^ (b as usize).wrapping_mul(131)) % Self::SLOTS
    }

    fn pairs(line: &str) -> impl Iterator<Item = usize> + '_ {
        line.chars()
            .zip(line.chars().skip(1))
            .map(|(a, b)| Self::slot(a, b))
    }

    fn of(probe: &str) -> Self {
        let mut table = vec![0u16; Self::SLOTS];
        let mut total = 0;
        for slot in Self::pairs(probe) {
            table[slot] = table[slot].saturating_add(1);
            total += 1;
        }
        Self {
            table,
            total,
            touched: Vec::new(),
        }
    }

    /// Sørensen–Dice coefficient of the probe's pairs and `line`'s (hash
    /// collisions can only raise it, slightly).
    fn dice(&mut self, line: &str) -> f32 {
        let (mut shared, mut count) = (0usize, 0usize);
        for slot in Self::pairs(line) {
            count += 1;
            if self.table[slot] > 0 {
                self.table[slot] -= 1;
                self.touched.push(slot);
                shared += 1;
            }
        }
        for slot in self.touched.drain(..) {
            self.table[slot] += 1;
        }
        if self.total == 0 || count == 0 {
            return 0.0;
        }
        2.0 * shared as f32 / (self.total + count) as f32
    }
}

/// A regex that matched nothing: say whether a flag would have made it
/// match, else show lines holding its longest literal piece.
pub(crate) fn regex_not_found(rel: &str, body: &str, pattern: &str) -> String {
    let mut out = format!("pattern matched nothing in {rel}.");
    let retry = |prefix: &str| {
        super::edit_regex::build_regex(&format!("{prefix}{pattern}"))
            .ok()
            .map(|re| re.find_iter(body).count())
            .filter(|n| *n > 0)
    };
    if let Some(n) = retry("(?i)") {
        let _ = write!(
            out,
            " It matches {n} place(s) ignoring case; add (?i) if that is meant."
        );
        return out;
    }
    if pattern.contains('.')
        && let Some(n) = retry("(?s)")
    {
        let _ = write!(
            out,
            " It matches {n} place(s) when `.` may cross lines; add (?s) if that is meant."
        );
        return out;
    }
    let literal = pattern
        .split(|c: char| "\\.^$*+?()[]{}|".contains(c))
        .max_by_key(|piece| piece.len())
        .unwrap_or_default();
    if literal.trim().len() < 3 {
        out.push_str(" Read the file for its current text.");
        return out;
    }
    let lines = line_map(body);
    let holding: Vec<String> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| body[l.start..l.end].contains(literal))
        .take(5)
        .map(|(i, l)| format!("  {:>5} | {}", i + 1, clip(&body[l.start..l.end])))
        .collect();
    if holding.is_empty() {
        let _ = write!(
            out,
            " Not even its literal part `{}` occurs; read the file for its current text.",
            clip(literal)
        );
    } else {
        let _ = write!(
            out,
            " Lines holding its literal part `{}`:\n{}",
            clip(literal),
            holding.join("\n")
        );
    }
    out
}

#[cfg(test)]
#[path = "edit_teach_tests.rs"]
mod edit_teach_tests;
