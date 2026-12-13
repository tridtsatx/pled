//! Reads the unified diffs Pled Harness's edit tools leave in a tool call's preview
//! and in a permission's detail (`--- a/x` / `+++ b/x` / `@@ -a,b +c,d @@`, as
//! `pled_harness_render::unified_diff` writes them) back into per-hunk old/new text
//! for ACP `Diff` content.
//!
//! The parser is strict: every hunk must hold exactly the lines its header
//! counts. A display copy cut in the middle (`truncate_head_tail`,
//! `cap_output_bytes`) fails that check, and the caller falls back to text.

#[cfg(test)]
#[path = "unified_diff_tests.rs"]
mod unified_diff_tests;

/// One hunk: the old and new side of a changed region, context included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hunk {
    /// Path from the `+++ b/<path>` header, as the tool wrote it.
    pub path: String,
    /// First line of the hunk in the old file (1-based; 0 for an empty file).
    pub old_start: u32,
    pub old_len: u32,
    /// First line of the hunk in the new file (1-based; 0 when it is empty).
    pub new_start: u32,
    pub old_text: String,
    pub new_text: String,
}

/// Every hunk of `text`, or `None` unless the whole text after an optional
/// preamble (a `new file, N lines` head) is a complete unified diff.
pub(crate) fn parse(text: &str) -> Option<Vec<Hunk>> {
    let mut lines = text
        .lines()
        .skip_while(|line| !line.starts_with("--- "))
        .peekable();
    let mut hunks = Vec::new();
    let mut path: Option<&str> = None;
    while let Some(line) = lines.next() {
        if line.is_empty() {
            // Separator between files or hunks; never inside one, where the
            // line counts decide.
            continue;
        }
        if line.starts_with("--- ") {
            let new = lines.next()?.strip_prefix("+++ ")?;
            path = Some(new.strip_prefix("b/").unwrap_or(new));
            continue;
        }
        let (old_start, old_len, new_start, new_len) = parse_header(line)?;
        let mut hunk = Hunk {
            path: path?.to_owned(),
            old_start,
            old_len,
            new_start,
            old_text: String::new(),
            new_text: String::new(),
        };
        let (mut old_left, mut new_left) = (old_len, new_len);
        // Which sides the previous line went to, for `\ No newline at end of file`.
        let mut last = (false, false);
        loop {
            if old_left == 0 && new_left == 0 {
                if lines.peek().is_some_and(|next| next.starts_with('\\')) {
                    lines.next();
                    strip_newline(&mut hunk, last);
                }
                break;
            }
            let line = lines.next()?;
            let (old, new) = match line.as_bytes().first() {
                Some(b' ') => (true, true),
                Some(b'-') => (true, false),
                Some(b'+') => (false, true),
                Some(b'\\') => {
                    strip_newline(&mut hunk, last);
                    continue;
                }
                _ => return None,
            };
            let body = &line[1..];
            if old {
                old_left = old_left.checked_sub(1)?;
                hunk.old_text.push_str(body);
                hunk.old_text.push('\n');
            }
            if new {
                new_left = new_left.checked_sub(1)?;
                hunk.new_text.push_str(body);
                hunk.new_text.push('\n');
            }
            last = (old, new);
        }
        hunks.push(hunk);
    }
    (!hunks.is_empty()).then_some(hunks)
}

fn strip_newline(hunk: &mut Hunk, (old, new): (bool, bool)) {
    if old && hunk.old_text.ends_with('\n') {
        hunk.old_text.pop();
    }
    if new && hunk.new_text.ends_with('\n') {
        hunk.new_text.pop();
    }
}

/// `@@ -a[,b] +c[,d] @@[ section]` → `(a, b, c, d)`; a missing length is 1.
fn parse_header(line: &str) -> Option<(u32, u32, u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, _section) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let (old_start, old_len) = parse_range(old)?;
    let (new_start, new_len) = parse_range(new)?;
    Some((old_start, old_len, new_start, new_len))
}

fn parse_range(range: &str) -> Option<(u32, u32)> {
    match range.split_once(',') {
        Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
        None => Some((range.parse().ok()?, 1)),
    }
}
