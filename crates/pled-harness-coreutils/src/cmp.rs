//! `cmp [-l] [-s] [-n LIMIT] [-i SKIP[:SKIP2]] FILE1 FILE2`: compare two files byte by byte.
//! Exit 0 when identical, 1 when they differ, 2 on trouble (as GNU cmp).

use std::path::Path;

use crate::args::{Flag, parse, parse_usize, sw, val};
use crate::io::inputs;
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "cmp_tests.rs"]
mod cmp_tests;

fn trouble(message: impl Into<String>) -> UtilResult {
    Ok(UtilOutput::error(2, format!("cmp: {}", message.into())))
}

fn line_of(data: &[u8], index: usize) -> usize {
    1 + data[..index].iter().filter(|b| **b == b'\n').count()
}

pub fn cmp(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("l", 'l', "verbose"),
        sw("s", 's', "quiet"),
        sw("s", '\0', "silent"),
        val("n", 'n', "bytes"),
        val("i", 'i', "ignore-initial"),
    ];
    let p = parse(args, SPEC, false)?;
    if p.operands.len() != 2 {
        return Err(UtilError::usage("expected FILE1 FILE2"));
    }
    if p.has("l") && p.has("s") {
        return Err(UtilError::usage("-l and -s are mutually exclusive"));
    }
    let limit = match p.get("n") {
        Some(n) => Some(parse_usize("byte limit", n)?),
        None => None,
    };
    let (skip1, skip2) = match p.get("i") {
        Some(text) => match text.split_once(':') {
            Some((a, b)) => (parse_usize("skip count", a)?, parse_usize("skip count", b)?),
            None => {
                let n = parse_usize("skip count", text)?;
                (n, n)
            }
        },
        None => (0, 0),
    };
    let files = match inputs(&p.operands, stdin, cwd) {
        Ok(files) => files,
        Err(UtilError::Usage(m) | UtilError::Failed(m)) => return trouble(m),
    };
    let (name1, name2) = (&files[0].name, &files[1].name);
    let a = files[0].data.get(skip1..).unwrap_or_default();
    let b = files[1].data.get(skip2..).unwrap_or_default();
    let (a, b) = match limit {
        Some(n) => (&a[..a.len().min(n)], &b[..b.len().min(n)]),
        None => (a, b),
    };
    let common = a.len().min(b.len());
    let width = common.max(1).to_string().len();
    let mut out = String::new();
    let mut differ = false;
    for i in 0..common {
        if a[i] == b[i] {
            continue;
        }
        differ = true;
        if p.has("l") {
            out.push_str(&format!("{:>width$} {:>3o} {:>3o}\n", i + 1, a[i], b[i]));
        } else {
            if !p.has("s") {
                out.push_str(&format!(
                    "{name1} {name2} differ: byte {}, line {}\n",
                    i + 1,
                    line_of(a, i)
                ));
            }
            return Ok(UtilOutput::with_code(out, 1));
        }
    }
    let mut result = UtilOutput::with_code(out, i32::from(differ));
    if a.len() != b.len() {
        result.code = 1;
        if !p.has("s") {
            let (short, data) = if a.len() < b.len() {
                (name1, a)
            } else {
                (name2, b)
            };
            result.stderr = if data.is_empty() {
                format!("cmp: EOF on {short} which is empty\n")
            } else {
                format!(
                    "cmp: EOF on {short} after byte {}, in line {}\n",
                    data.len(),
                    line_of(data, data.len() - 1)
                )
            };
        }
    }
    Ok(result)
}
