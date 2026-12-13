//! `true`, `false` and `test`/`[`: POSIX primaries and binary operators over file metadata
//! and strings.

use std::path::Path;

use crate::args::parse;
use crate::io::resolve;
use crate::{UtilError, UtilOutput, UtilResult};

/// `true`
pub fn true_cmd(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    parse(args, &[], false)?;
    Ok(UtilOutput::ok(""))
}

/// `false`
pub fn false_cmd(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    parse(args, &[], false)?;
    Ok(UtilOutput::with_code("", 1))
}

// ------------------------------------------------------------------- test

fn meta(path: &Path) -> Option<std::fs::Metadata> {
    std::fs::metadata(path).ok()
}

fn unary(op: &str, arg: &str, cwd: &Path) -> Result<bool, UtilError> {
    let path = resolve(cwd, arg);
    Ok(match op {
        "-e" => path.exists(),
        "-f" => meta(&path).is_some_and(|m| m.is_file()),
        "-d" => meta(&path).is_some_and(|m| m.is_dir()),
        "-r" => path.exists(),
        "-w" => path.exists() && !meta(&path).is_some_and(|m| m.permissions().readonly()),
        "-x" => crate::env::is_executable(&path),
        "-s" => meta(&path).is_some_and(|m| m.len() > 0),
        "-L" | "-h" => std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()),
        "-z" => arg.is_empty(),
        "-n" => !arg.is_empty(),
        "-t" => false,
        other => {
            return Err(UtilError::usage(format!(
                "unsupported unary operator '{other}'"
            )));
        }
    })
}

fn binary(left: &str, op: &str, right: &str) -> Result<bool, UtilError> {
    let int = || -> Result<(i64, i64), UtilError> {
        let a = left
            .trim()
            .parse::<i64>()
            .map_err(|_| UtilError::usage(format!("integer expression expected: '{left}'")))?;
        let b = right
            .trim()
            .parse::<i64>()
            .map_err(|_| UtilError::usage(format!("integer expression expected: '{right}'")))?;
        Ok((a, b))
    };
    Ok(match op {
        "=" | "==" => left == right,
        "!=" => left != right,
        "<" => left < right,
        ">" => left > right,
        "-eq" => {
            let (a, b) = int()?;
            a == b
        }
        "-ne" => {
            let (a, b) = int()?;
            a != b
        }
        "-lt" => {
            let (a, b) = int()?;
            a < b
        }
        "-le" => {
            let (a, b) = int()?;
            a <= b
        }
        "-gt" => {
            let (a, b) = int()?;
            a > b
        }
        "-ge" => {
            let (a, b) = int()?;
            a >= b
        }
        other => {
            return Err(UtilError::usage(format!(
                "unsupported binary operator '{other}'"
            )));
        }
    })
}

fn evaluate(args: &[String], cwd: &Path) -> Result<bool, UtilError> {
    let mut words: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut negate = false;
    while words.first() == Some(&"!") {
        negate = !negate;
        words.remove(0);
    }
    let value = match words.as_slice() {
        [] => false,
        [one] => !one.is_empty(),
        [op, arg] => unary(op, arg, cwd)?,
        [left, op, right] => binary(left, op, right)?,
        _ => {
            return Err(UtilError::usage(
                "expected 1-3 arguments (use the shell for -a/-o)",
            ));
        }
    };
    Ok(value != negate)
}

/// `test EXPR` / `[ EXPR ]`
pub fn test(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    evaluate(args, cwd).map(|value| UtilOutput::with_code("", if value { 0 } else { 1 }))
}

/// `[ EXPR ]`: `test` with a required closing `]`.
pub fn bracket(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    match args.split_last() {
        Some((last, rest)) if last == "]" => test(rest, stdin, cwd),
        _ => Err(UtilError::usage("missing `]`")),
    }
}
