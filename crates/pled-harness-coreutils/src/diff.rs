//! `diff [-u] [-U N] [-q] FILE1 FILE2`: normal (default) or unified diffs via `similar`.

use std::path::Path;

use std::ops::Range;

use similar::{DiffTag, TextDiff};

use crate::args::{Flag, parse, parse_usize, sw, val};
use crate::io::inputs;
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "diff_tests.rs"]
mod diff_tests;

/// Exit 0 when identical, 1 when different. Output is the normal format, or unified with
/// `-u`/`-U N`.
pub fn diff(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("u", 'u', ""),
        val("U", 'U', "unified"),
        sw("q", 'q', "brief"),
    ];
    let p = parse(args, SPEC, false)?;
    if p.operands.len() != 2 {
        return Err(UtilError::usage("expected exactly two files: FILE1 FILE2"));
    }
    let context = match p.get("U") {
        Some(n) => parse_usize("context length", n)?,
        None => 3,
    };
    let ins = inputs(&p.operands, stdin, cwd)?;
    let (a, b) = (&ins[0], &ins[1]);
    if a.data == b.data {
        return Ok(UtilOutput::ok(Vec::new()));
    }
    if a.data.contains(&0) || b.data.contains(&0) {
        return Ok(UtilOutput::with_code(
            format!("Binary files {} and {} differ\n", a.name, b.name),
            1,
        ));
    }
    if p.has("q") {
        return Ok(UtilOutput::with_code(
            format!("Files {} and {} differ\n", a.name, b.name),
            1,
        ));
    }
    let old = String::from_utf8_lossy(&a.data);
    let new = String::from_utf8_lossy(&b.data);
    let old_text: &str = &old;
    let new_text: &str = &new;
    let text_diff = TextDiff::from_lines(old_text, new_text);
    if !(p.has("u") || p.has("U")) {
        return Ok(UtilOutput::with_code(
            normal_diff(&text_diff, old_text, new_text),
            1,
        ));
    }
    let mut unified = text_diff.unified_diff();
    unified.context_radius(context).header(&a.name, &b.name);
    Ok(UtilOutput::with_code(unified.to_string(), 1))
}

/// `3` or `3,5`, 1-based, as the normal format writes a line range.
fn range_text(r: &Range<usize>) -> String {
    match r.len() {
        1 => format!("{}", r.start + 1),
        _ => format!("{},{}", r.start + 1, r.end),
    }
}

fn push_lines(out: &mut String, mark: &str, lines: &[&str]) {
    for line in lines {
        out.push_str(mark);
        out.push_str(line);
        if !line.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    }
}

/// The classic `1c1` / `2a3` / `4d3` format: one hunk per run of changed lines.
fn normal_diff(diff: &TextDiff<'_, '_, '_, str>, old: &str, new: &str) -> String {
    let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = new.split_inclusive('\n').collect();
    let mut hunks: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let mut open: Option<(Range<usize>, Range<usize>)> = None;
    for op in diff.ops() {
        let (tag, o, n) = op.as_tag_tuple();
        if tag == DiffTag::Equal {
            hunks.extend(open.take());
        } else if let Some((ho, hn)) = &mut open {
            ho.end = o.end;
            hn.end = n.end;
        } else {
            open = Some((o, n));
        }
    }
    hunks.extend(open);
    let mut out = String::new();
    for (o, n) in hunks {
        let (a, b) = (range_text(&o), range_text(&n));
        match (o.is_empty(), n.is_empty()) {
            (true, _) => out.push_str(&format!("{}a{b}\n", o.start)),
            (_, true) => out.push_str(&format!("{a}d{}\n", n.start)),
            _ => out.push_str(&format!("{a}c{b}\n")),
        }
        push_lines(&mut out, "< ", &old_lines[o.clone()]);
        if !o.is_empty() && !n.is_empty() {
            out.push_str("---\n");
        }
        push_lines(&mut out, "> ", &new_lines[n]);
    }
    out
}
