//! OSC 8 hyperlinks over the files the conversation names, so the terminal opens them:
//! `pled://file/<path>` links and paths (absolute, `~/…`, `./…`, `../…`, or relative with a `/` and
//! a file name with an extension) become `file://` links. A post-pass over the drawn buffer:
//! the link's first cell carries the escape sequence and the whole word with a forced width,
//! the cells it covers are skipped by the diff. Nothing is checked on disk (a link to a
//! missing file opens nothing); words with other characters than printable ASCII are left
//! alone, so wide characters never sit under a link.

use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

use pled_harness_types::FILE_LINK_PREFIX;
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;

const LEADING: &[char] = &['(', '[', '{', '<', '"', '\'', '`'];
const TRAILING: &[char] = &[
    ')', ']', '}', '>', '"', '\'', '`', ',', '.', ';', ':', '!', '?',
];
const NOT_IN_PATHS: &[char] = &['*', '?', '<', '>', '|', '"', '`', '{', '}', '$', '=', '\\'];

/// Links the paths drawn in `area` of `buf`; relative ones resolve against `cwd`.
pub fn apply(buf: &mut Buffer, area: Rect, cwd: &Path) {
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        let row: Vec<Option<char>> = (area.left()..area.right())
            .map(|x| ascii_char(buf[(x, y)].symbol()))
            .collect();
        for (start, len) in words(&row) {
            let word: String = row[start..start + len].iter().flatten().collect();
            let (lead, trimmed) = trim(&word);
            let Some(url) = link_url(trimmed, cwd) else {
                continue;
            };
            let x0 = area.left() + (start + lead) as u16;
            link_cells(buf, x0, y, trimmed, &url);
        }
    }
}

/// The `file://` URL `word` links to, if it names a file.
pub fn link_url(word: &str, cwd: &Path) -> Option<String> {
    let path = match word.strip_prefix(FILE_LINK_PREFIX) {
        Some(rest) => rest,
        None if looks_like_path(word) => word,
        None => return None,
    };
    let path = strip_line(path);
    if path.is_empty() {
        return None;
    }
    let path = path.trim_start_matches("./");
    let full: PathBuf = match path.strip_prefix("~/") {
        Some(rest) => std::env::home_dir()?.join(rest),
        None => cwd.join(path),
    };
    let mut url = String::from("file://");
    for ch in full.to_string_lossy().chars() {
        match ch {
            '%' => url.push_str("%25"),
            ' ' => url.push_str("%20"),
            '#' => url.push_str("%23"),
            '?' => url.push_str("%3F"),
            other => url.push(other),
        }
    }
    Some(url)
}

fn looks_like_path(word: &str) -> bool {
    if word.contains("://") || word.starts_with('-') || word.contains(NOT_IN_PATHS) {
        return false;
    }
    let path = strip_line(word);
    if !path.chars().any(|ch| ch.is_ascii_alphanumeric()) {
        return false;
    }
    let rooted = ["/", "~/", "./", "../"]
        .iter()
        .any(|root| path.starts_with(root))
        && !path.starts_with("//");
    let named = path.contains('/')
        && path.rsplit('/').next().is_some_and(|name| {
            name.rsplit_once('.').is_some_and(|(stem, ext)| {
                !stem.is_empty()
                    && (1..=12).contains(&ext.len())
                    && ext.chars().all(|ch| ch.is_ascii_alphanumeric())
                    && ext.chars().any(|ch| ch.is_ascii_alphabetic())
            })
        });
    rooted || named
}

/// `path:12` and `path:12:3` without the line and column.
fn strip_line(word: &str) -> &str {
    let mut path = word;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => {
                path = head;
            }
            _ => break,
        }
    }
    path
}

fn ascii_char(symbol: &str) -> Option<char> {
    let mut chars = symbol.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if ch.is_ascii_graphic() => Some(ch),
        _ => None,
    }
}

/// Runs of printable ASCII cells: `(start, len)`.
fn words(row: &[Option<char>]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (ix, cell) in row.iter().enumerate() {
        match (cell, start) {
            (Some(_), None) => start = Some(ix),
            (None, Some(begin)) => {
                out.push((begin, ix - begin));
                start = None;
            }
            (Some(_), Some(_)) | (None, None) => {}
        }
    }
    if let Some(begin) = start {
        out.push((begin, row.len() - begin));
    }
    out
}

/// Punctuation around a word: the leading count and the word without it.
fn trim(word: &str) -> (usize, &str) {
    let rest = word.trim_start_matches(LEADING);
    (word.len() - rest.len(), rest.trim_end_matches(TRAILING))
}

/// Puts the link over the cells of `word` starting at `(x0, y)`, when they share one style.
fn link_cells(buf: &mut Buffer, x0: u16, y: u16, word: &str, url: &str) {
    let Ok(width) = u16::try_from(word.len()) else {
        return;
    };
    let Some(forced) = NonZeroU16::new(width) else {
        return;
    };
    let style = buf[(x0, y)].style();
    if (x0..x0 + width).any(|x| buf[(x, y)].style() != style) {
        return;
    }
    buf[(x0, y)]
        .set_symbol(&format!("\x1b]8;;{url}\x1b\\{word}\x1b]8;;\x1b\\"))
        .set_diff_option(CellDiffOption::ForcedWidth(forced));
    for x in x0 + 1..x0 + width {
        buf[(x, y)].set_diff_option(CellDiffOption::Skip);
    }
}

#[cfg(test)]
#[path = "hyperlinks_tests.rs"]
mod hyperlinks_tests;
