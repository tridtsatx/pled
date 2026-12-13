//! `grep [-i] [-v] [-n] [-c] [-l] [-L] [-w] [-x] [-F] [-E] [-e PAT]... [-h] [-H] [-q] [-o]
//! [-m N] [-r] [-A N] [-B N] [-C N] [PATTERN] [FILE...]`.
//!
//! Lines are matched on their logical content: one trailing `\r` is stripped, so CRLF files
//! behave like LF files, and the printed line is the stripped one followed by `\n`.
//! Patterns are POSIX basic regexes (extended with `-E`, literal with `-F`); a pattern with
//! a back-reference runs on a back-tracking engine ([`crate::re`]). Several `-e` patterns
//! (or one per line) match as alternatives. Context (`-A/-B/-C/-NUM`) marks context lines
//! with `-` instead of `:` and separates non-adjacent groups with `--`.

use std::path::Path;

use crate::args::{Flag, parse, parse_usize, sw, val};
use crate::grep_scan::{Matcher, ScanOpts, scan};
use crate::io::{read_stream, resolve};
use crate::re::{Anchor, Flavor, Re, Syntax};
use crate::{MAX_INPUT_BYTES, UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "grep_tests.rs"]
mod grep_tests;

const MAX_WALK_ENTRIES: usize = 100_000;
const MAX_WALK_DEPTH: usize = 64;
const MAX_CONTEXT: usize = 100_000;

struct FileText {
    name: String,
    text: String,
}

fn collect_files(
    cwd: &Path,
    operands: &[String],
    recursive: bool,
    out: &mut Vec<FileText>,
    errors: &mut Vec<String>,
) -> bool {
    let mut truncated = false;
    let mut budget = MAX_WALK_ENTRIES;
    for operand in operands {
        // A file the caller has open for this name (a shell's `/dev/fd/N`, `<(cmd)`).
        let read = crate::open_files::with_open(operand, |file| read_stream(file, operand));
        if let Some(read) = read {
            match read {
                Ok(data) => out.push(FileText {
                    name: operand.clone(),
                    text: String::from_utf8_lossy(&data).into_owned(),
                }),
                Err(e) => errors.push(e.to_string()),
            }
            continue;
        }
        let path = resolve(cwd, operand);
        let Ok(meta) = std::fs::metadata(&path) else {
            errors.push(format!("{operand}: No such file or directory"));
            continue;
        };
        if meta.is_dir() {
            if !recursive {
                errors.push(format!("{operand}: Is a directory"));
                continue;
            }
            truncated |= walk(&path, operand, 0, &mut budget, out, errors);
        } else {
            push_file(&path, operand, out, errors);
        }
    }
    truncated
}

fn walk(
    path: &Path,
    shown: &str,
    depth: usize,
    budget: &mut usize,
    out: &mut Vec<FileText>,
    errors: &mut Vec<String>,
) -> bool {
    if depth > MAX_WALK_DEPTH || *budget == 0 {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        errors.push(format!("{shown}: cannot read directory"));
        return false;
    };
    let mut truncated = false;
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    crate::platform::sort_names(&mut names);
    for name in names {
        *budget = budget.saturating_sub(1);
        let child = path.join(&name);
        let child_shown = crate::platform::join_display(shown, &name);
        let child_shown = child_shown
            .strip_prefix("./")
            .unwrap_or(&child_shown)
            .to_string();
        match std::fs::symlink_metadata(&child) {
            Ok(meta) if meta.is_dir() => {
                truncated |= walk(&child, &child_shown, depth + 1, budget, out, errors);
            }
            Ok(meta) if meta.is_file() => push_file(&child, &child_shown, out, errors),
            // Like grep -r, follow only links named on the command line.
            Ok(_) | Err(_) => {}
        }
    }
    truncated
}

fn push_file(path: &Path, shown: &str, out: &mut Vec<FileText>, errors: &mut Vec<String>) {
    match read_text(path) {
        Ok(text) => out.push(FileText {
            name: shown.to_string(),
            text,
        }),
        Err(reason) => errors.push(format!("{shown}: {reason}")),
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_INPUT_BYTES {
        return Err(format!("file too large (limit {MAX_INPUT_BYTES} bytes)"));
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

pub(crate) fn options(args: &[String]) -> Result<crate::args::Parsed, UtilError> {
    const SPEC: &[Flag] = &[
        sw("i", 'i', "ignore-case"),
        sw("v", 'v', "invert-match"),
        sw("n", 'n', "line-number"),
        sw("c", 'c', "count"),
        sw("l", 'l', "files-with-matches"),
        sw("L", 'L', "files-without-match"),
        sw("w", 'w', "word-regexp"),
        sw("x", 'x', "line-regexp"),
        sw("F", 'F', "fixed-strings"),
        sw("E", 'E', "extended-regexp"),
        val("e", 'e', "regexp"),
        sw("h", 'h', "no-filename"),
        sw("H", 'H', "with-filename"),
        sw("q", 'q', "quiet"),
        sw("o", 'o', "only-matching"),
        val("m", 'm', "max-count"),
        sw("r", 'r', "recursive"),
        val("A", 'A', "after-context"),
        val("B", 'B', "before-context"),
        val("C", 'C', "context"),
        val("group", '\0', "group-separator"),
        sw("nogroup", '\0', "no-group-separator"),
    ];
    parse(args, SPEC, true)
}

/// `grep ...`: search input lines for a pattern.
pub fn grep(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    let p = options(args)?;
    let (patterns, files): (Vec<String>, Vec<String>) = if p.has("e") {
        (
            p.all("e").iter().map(|s| s.to_string()).collect(),
            p.operands.clone(),
        )
    } else {
        match p.operands.split_first() {
            Some((first, rest)) => (vec![first.clone()], rest.to_vec()),
            None => return Err(UtilError::usage("missing pattern")),
        }
    };
    let syntax = if p.has("F") {
        Syntax::Fixed
    } else if p.has("E") {
        Syntax::Extended
    } else {
        Syntax::Basic
    };
    let anchor = if p.has("x") {
        Anchor::Line
    } else {
        Anchor::None
    };
    let flavor = Flavor::new(syntax).ignore_case(p.has("i")).anchored(anchor);
    let mut res = Vec::new();
    for pattern in patterns.iter().flat_map(|p| p.split('\n')) {
        res.push(Re::new(pattern, flavor)?);
    }
    let context = |id: &str| -> Result<usize, UtilError> {
        match p.get(id) {
            Some(n) => Ok(parse_usize("context length", n)?.min(MAX_CONTEXT)),
            None => Ok(0),
        }
    };
    let both = match (p.get("C"), p.get("num")) {
        (Some(_), _) => context("C")?,
        (None, Some(n)) => parse_usize("context length", n)?.min(MAX_CONTEXT),
        (None, None) => 0,
    };
    let before = if p.has("B") { context("B")? } else { both };
    let after = if p.has("A") { context("A")? } else { both };
    let group_sep = if p.has("nogroup") {
        None
    } else {
        Some(p.get("group").unwrap_or("--").to_string())
    };
    let count = p.has("c");
    let list = p.has("l") || p.has("L");
    let quiet = p.has("q");
    let scan_opts = ScanOpts {
        matcher: Matcher::new(res, p.has("w")),
        invert: p.has("v"),
        line_numbers: p.has("n"),
        only_matching: p.has("o"),
        max_count: match p.get("m") {
            Some(m) => Some(parse_usize("max count", m)?),
            None => None,
        },
        before,
        after,
        group_sep,
        emit: !(count || list || quiet),
    };
    let recursive = p.has("r");

    let mut inputs: Vec<FileText> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut truncated = false;
    if files.is_empty() && recursive {
        let dot = vec![".".to_string()];
        truncated = collect_files(cwd, &dot, true, &mut inputs, &mut errors);
    } else if files.is_empty() {
        match stdin {
            Some(data) if data.len() as u64 <= MAX_INPUT_BYTES => inputs.push(FileText {
                // GNU grep's label for implicit stdin.
                name: "(standard input)".to_string(),
                text: String::from_utf8_lossy(data).into_owned(),
            }),
            Some(_) => return Err(UtilError::failed("standard input too large")),
            None => {
                return Err(UtilError::usage(
                    "missing input: give a file or pipe data in",
                ));
            }
        }
    } else {
        truncated = collect_files(cwd, &files, recursive, &mut inputs, &mut errors);
    }
    let show_names = !p.has("h") && (p.has("H") || inputs.len() > 1 || recursive);

    let mut out = String::new();
    let mut matched_any = false;
    let mut printed_any = false;
    for input in &inputs {
        let hits = scan(
            &scan_opts,
            &input.name,
            show_names,
            &input.text,
            &mut printed_any,
            &mut out,
        )?;
        if hits > 0 {
            matched_any = true;
        }
        if p.has("l") {
            if hits > 0 {
                out.push_str(&format!("{}\n", input.name));
            }
        } else if p.has("L") {
            if hits == 0 {
                out.push_str(&format!("{}\n", input.name));
            }
        } else if count {
            let prefix = if show_names {
                format!("{}:", input.name)
            } else {
                String::new()
            };
            out.push_str(&format!("{prefix}{hits}\n"));
        }
    }
    let code = match (matched_any, errors.is_empty()) {
        (true, _) => 0,
        (false, true) => 1,
        (false, false) => 2,
    };
    let mut result = UtilOutput::with_code(if quiet { String::new() } else { out }, code);
    if !quiet && !errors.is_empty() {
        result.stderr = errors
            .iter()
            .map(|e| format!("grep: {e}\n"))
            .collect::<String>();
    }
    if truncated {
        result.truncated = true;
        result
            .stderr
            .push_str("grep: directory walk limit reached\n");
    }
    Ok(result)
}
