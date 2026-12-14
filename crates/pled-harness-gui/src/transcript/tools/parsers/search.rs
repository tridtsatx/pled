//! Helpers for parsing search output (`path:N:text` hits, `path-N-text` context rows, `--`
//! breaks) and directory listing entries.

use pled_harness_render::syntax::{Lexer, Token, detect_lang};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMatchLine {
    pub line_number: usize,
    pub text: String,
    /// `false` for a context row around a hit.
    pub is_match: bool,
    /// Lines of the file are skipped (or the output was cut) between the previous row and this one.
    pub gap_before: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchFileGroup {
    pub path: String,
    pub matches: Vec<SearchMatchLine>,
}

/// Parsed search output: per-file rows in output order, plus footnotes (`— …` notes, cut
/// markers, and any row that fit neither shape, so nothing is dropped silently).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResults {
    pub groups: Vec<SearchFileGroup>,
    pub notes: Vec<String>,
}

/// Parses grep/ripgrep-style output (`path:N:text` hits, `path-N-text` context rows, `--`
/// separators) into per-file groups. `None` when there is no hit or most rows fit no known
/// shape: the caller then shows the output as plain text.
pub fn parse_search_matches(output: &str) -> Option<SearchResults> {
    let rows: Vec<&str> = output
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();

    // Context rows are `path-N-text`, ambiguous on their own (`-` is common in paths): they
    // are recognised only for paths a hit row names, longest path first.
    let mut paths: Vec<&str> = rows
        .iter()
        .filter_map(|row| split_row(row, ':').map(|(path, _, _)| path))
        .collect();
    if paths.is_empty() {
        return None;
    }
    paths.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    paths.dedup();
    // A context row whose text holds `:N:` (`a.rs-3-x::y:4:z`) also reads as a hit for the
    // phantom path `a.rs-3-x::y`; a path that is another path's context row is not a file.
    let phantoms: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|p| split_context_row(p, &paths).is_some_and(|(real, _, _)| real != *p))
        .collect();
    paths.retain(|p| !phantoms.contains(p));

    let mut groups: Vec<SearchFileGroup> = Vec::new();
    let mut notes = Vec::new();
    let mut recognized = 0usize;
    let mut unknown = 0usize;
    let mut pending_gap = false;

    for row in rows {
        let trimmed = row.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "--" {
            pending_gap = true;
            continue;
        }
        if trimmed.starts_with("— ") || is_cut_marker(trimmed) {
            pending_gap |= is_cut_marker(trimmed);
            notes.push(trimmed.to_owned());
            continue;
        }
        let parsed = split_row(row, ':')
            .filter(|(path, _, _)| paths.contains(path))
            .map(|(path, n, text)| (path, n, text, true))
            .or_else(|| split_context_row(row, &paths).map(|(p, n, t)| (p, n, t, false)));
        let Some((path, line_number, text, is_match)) = parsed else {
            unknown += 1;
            notes.push(trimmed.to_owned());
            continue;
        };
        recognized += 1;
        let gap_before = std::mem::take(&mut pending_gap);
        let entry = SearchMatchLine {
            line_number,
            text: text.trim_end().to_owned(),
            is_match,
            gap_before,
        };
        if let Some(group) = groups.iter_mut().find(|g| g.path == path) {
            group.matches.push(entry);
        } else {
            groups.push(SearchFileGroup {
                path: path.to_owned(),
                matches: vec![SearchMatchLine {
                    gap_before: false,
                    ..entry
                }],
            });
        }
    }

    if unknown > recognized {
        return None;
    }
    for group in &mut groups {
        mark_skips(group);
        dedent(group);
    }
    Some(SearchResults { groups, notes })
}

/// `[... N characters truncated ...]`: the daemon cut the output here.
fn is_cut_marker(row: &str) -> bool {
    row.starts_with("[... ") && row.ends_with("truncated ...]")
}

/// Splits `path{sep}N{sep}text` at the first `{sep}digits{sep}` after a non-empty,
/// whitespace-free path.
fn split_row(row: &str, sep: char) -> Option<(&str, usize, &str)> {
    for (ix, _) in row.match_indices(sep) {
        let path = &row[..ix];
        if path.is_empty() || path.contains(char::is_whitespace) {
            return None;
        }
        if let Some((n, text)) = split_number(&row[ix + 1..], sep) {
            return Some((path, n, text));
        }
    }
    None
}

/// `N{sep}text` → `(N, text)`.
fn split_number(rest: &str, sep: char) -> Option<(usize, &str)> {
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || !rest[digits..].starts_with(sep) {
        return None;
    }
    let n = rest[..digits].parse().ok()?;
    Some((n, &rest[digits + sep.len_utf8()..]))
}

/// A `path-N-text` context row for one of the hit `paths` (sorted longest first).
fn split_context_row<'a>(row: &'a str, paths: &[&'a str]) -> Option<(&'a str, usize, &'a str)> {
    paths.iter().find_map(|&path| {
        let rest = row.strip_prefix(path)?.strip_prefix('-')?;
        split_number(rest, '-').map(|(n, text)| (path, n, text))
    })
}

/// With context rows shown, a jump in line numbers is a break worth drawing; bare hits are
/// always apart, and a break between each would only be noise.
fn mark_skips(group: &mut SearchFileGroup) {
    if group.matches.iter().all(|m| m.is_match) {
        return;
    }
    for ix in 1..group.matches.len() {
        let prev = group.matches[ix - 1].line_number;
        let line = &mut group.matches[ix];
        if line.line_number != prev.saturating_add(1) {
            line.gap_before = true;
        }
    }
}

/// Strips the indentation all rows of a group share, keeping their relative indentation.
fn dedent(group: &mut SearchFileGroup) {
    let indent = group
        .matches
        .iter()
        .filter(|m| !m.text.trim().is_empty())
        .map(|m| m.text.len() - m.text.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);
    if indent == 0 {
        return;
    }
    for m in &mut group.matches {
        // Leading spaces/tabs are ASCII, so `indent` is a char boundary on every non-blank row.
        m.text = m.text.get(indent..).unwrap_or("").to_owned();
    }
}

/// Syntax tokens for each row of `group`, lexed by the language of its path (empty tokens
/// when the language is unknown). The lexer restarts at every break between rows, so a
/// construct opened above a skipped stretch does not colour what follows it.
pub fn lex_search_group(group: &SearchFileGroup) -> Vec<Vec<Token>> {
    let Some(lang) = detect_lang(&group.path) else {
        return vec![Vec::new(); group.matches.len()];
    };
    let mut lexer: Option<Lexer> = None;
    let mut prev_line: Option<usize> = None;
    group
        .matches
        .iter()
        .map(|m| {
            let contiguous = !m.gap_before && prev_line.is_some_and(|p| m.line_number == p + 1);
            prev_line = Some(m.line_number);
            let lexer = match lexer.as_mut() {
                Some(lexer) if contiguous => lexer,
                _ => lexer.insert(Lexer::for_fragment(lang, &m.text)),
            };
            lexer.lex_line(&m.text)
        })
        .collect()
}

/// Parses non-empty listing entries (skipping `total <N>` headers and footnotes).
pub fn parse_list_entries(output: &str) -> Vec<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("— ")
                && !l.starts_with("total ")
                && !l.ends_with("characters truncated ...]")
        })
        .map(|line| extract_ls_entry_name(line).to_owned())
        .collect()
}

fn extract_ls_entry_name(line: &str) -> &str {
    // Handle `ls -la` lines like `-rw-r--r-- 1 user group 123 Dec 7 19:00 file.rs`
    if (line.starts_with('-') || line.starts_with('d') || line.starts_with('l'))
        && line.len() > 10
        && line.as_bytes()[10] == b' '
    {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 9 {
            return parts[8..].first().copied().unwrap_or(line);
        }
    }
    line
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod search_tests;
