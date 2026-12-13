//! `comm [-1] [-2] [-3] [--output-delimiter=STR] [--check-order|--nocheck-order] FILE1 FILE2`:
//! compare two sorted files line by line (columns: only in 1, only in 2, in both).
//! Lines compare bytewise, as in the C locale.

use std::cmp::Ordering;
use std::path::Path;

use crate::args::{Flag, parse, sw, val};
use crate::io::{inputs, text_lines};
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "comm_tests.rs"]
mod comm_tests;

pub fn comm(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("1", '1', ""),
        sw("2", '2', ""),
        sw("3", '3', ""),
        val("delim", '\0', "output-delimiter"),
        sw("check", '\0', "check-order"),
        sw("nocheck", '\0', "nocheck-order"),
    ];
    let p = parse(args, SPEC, false)?;
    if p.operands.len() != 2 {
        return Err(UtilError::usage("expected FILE1 FILE2"));
    }
    if p.has("check") && p.has("nocheck") {
        return Err(UtilError::usage(
            "--check-order and --nocheck-order are mutually exclusive",
        ));
    }
    let delim = p.get("delim").unwrap_or("\t");
    let shown = [!p.has("1"), !p.has("2"), !p.has("3")];
    let files = inputs(&p.operands, stdin, cwd)?;
    let texts: Vec<String> = files
        .iter()
        .map(|f| String::from_utf8_lossy(&f.data).into_owned())
        .collect();
    let a = text_lines(&texts[0]);
    let b = text_lines(&texts[1]);

    // Column 2 follows column 1 only when column 1 is shown; column 3 follows both.
    let prefix =
        |column: usize| -> String { delim.repeat(shown[..column].iter().filter(|s| **s).count()) };
    let mut out = String::new();
    let mut emit = |column: usize, line: &str| {
        if shown[column] {
            out.push_str(&prefix(column));
            out.push_str(line);
            out.push('\n');
        }
    };
    let (mut i, mut j) = (0, 0);
    let mut disorder: Option<usize> = None;
    let check = |lines: &[&str], at: usize| at > 0 && lines[at - 1] > lines[at];
    while i < a.len() || j < b.len() {
        if !p.has("nocheck") && disorder.is_none() {
            if i < a.len() && check(&a, i) {
                disorder = Some(1);
            } else if j < b.len() && check(&b, j) {
                disorder = Some(2);
            }
        }
        let order = match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) => x.cmp(y),
            (Some(_), None) => Ordering::Less,
            _ => Ordering::Greater,
        };
        match order {
            Ordering::Less => {
                emit(0, a[i]);
                i += 1;
            }
            Ordering::Greater => {
                emit(1, b[j]);
                j += 1;
            }
            Ordering::Equal => {
                emit(2, a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    let mut result = UtilOutput::ok(out);
    if let Some(file) = disorder {
        result.code = 1;
        result.stderr = format!("comm: file {file} is not in sorted order\n");
    }
    Ok(result)
}
