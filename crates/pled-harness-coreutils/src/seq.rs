//! `seq [-s SEP] [-w] [-f FORMAT] [FIRST [INCREMENT]] LAST`.
//!
//! Whole numbers are counted exactly (64-bit); anything with a decimal point or exponent is
//! computed as `FIRST + i * INCREMENT` in floating point and printed with as many decimals
//! as the longest of FIRST and INCREMENT. Output stops at [`MAX_OUTPUT_BYTES`].

use std::path::Path;

use crate::args::{Flag, parse, sw, val};
use crate::{MAX_OUTPUT_BYTES, UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "seq_tests.rs"]
mod seq_tests;

#[derive(Clone, Copy)]
enum Num {
    Int(i64),
    /// Value and the decimals it was written with.
    Float(f64, usize),
}

impl Num {
    fn parse(text: &str) -> Result<Num, UtilError> {
        let t = text.trim();
        if let Ok(n) = t.parse::<i64>() {
            return Ok(Num::Int(n));
        }
        let bad = || UtilError::usage(format!("invalid floating point argument: '{text}'"));
        let f: f64 = t.parse().map_err(|_| bad())?;
        if !f.is_finite() {
            return Err(bad());
        }
        // Decimals as written: digits after the point, before any exponent.
        let decimals = t
            .split(['e', 'E'])
            .next()
            .and_then(|m| m.split_once('.'))
            .map_or(0, |(_, frac)| frac.len());
        Ok(Num::Float(f, decimals))
    }

    fn value(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f, _) => f,
        }
    }

    fn decimals(self) -> usize {
        match self {
            Num::Int(_) => 0,
            Num::Float(_, d) => d,
        }
    }
}

/// The numbers of the sequence as `(value, exact integer when counting whole numbers)`.
fn sequence(first: Num, step: Num, last: Num) -> Box<dyn Iterator<Item = (f64, Option<i64>)>> {
    if let (Num::Int(a), Num::Int(s), Num::Int(z)) = (first, step, last) {
        return Box::new(
            std::iter::successors(Some(a), move |&i| i.checked_add(s))
                .take_while(move |&i| if s > 0 { i <= z } else { i >= z })
                .map(|i| (i as f64, Some(i))),
        );
    }
    let (a, s, z) = (first.value(), step.value(), last.value());
    // The small bias keeps 0.1 steps from losing the last element to rounding.
    let steps = ((z - a) / s + 1e-9).floor() + 1.0;
    let count = if steps.is_finite() && steps > 0.0 {
        steps as u64
    } else {
        0
    };
    Box::new((0..count).map(move |i| (a + i as f64 * s, None)))
}

pub fn seq(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        val("s", 's', "separator"),
        sw("w", 'w', "equal-width"),
        val("f", 'f', "format"),
    ];
    // `-5` is a number here, not an option: options end at the first number or word.
    let mut split = 0;
    while let Some(arg) = args.get(split) {
        if !arg.starts_with('-') || arg.trim().parse::<f64>().is_ok() {
            break;
        }
        let takes_value = matches!(arg.as_str(), "-s" | "-f" | "--separator" | "--format");
        split += if takes_value { 2 } else { 1 };
    }
    let split = split.min(args.len());
    let mut p = parse(&args[..split], SPEC, false)?;
    p.operands.extend(args[split..].iter().cloned());
    let nums: Vec<Num> = p
        .operands
        .iter()
        .map(|a| Num::parse(a))
        .collect::<Result<_, _>>()?;
    let (first, step, last) = match nums.as_slice() {
        [last] => (Num::Int(1), Num::Int(1), *last),
        [first, last] => (*first, Num::Int(1), *last),
        [first, step, last] => (*first, *step, *last),
        [] => return Err(UtilError::usage("missing operand")),
        _ => return Err(UtilError::usage("extra operand")),
    };
    if step.value() == 0.0 {
        return Err(UtilError::usage(format!(
            "invalid Zero increment value: '{}'",
            p.operands.get(1).map_or("0", String::as_str)
        )));
    }
    let format = p.get("f");
    if format.is_some() && p.has("w") {
        return Err(UtilError::usage(
            "format string may not be specified when printing equal width strings",
        ));
    }
    let separator = p.get("s").unwrap_or("\n");
    let places = first.decimals().max(step.decimals());
    let show = |value: f64, exact: Option<i64>| match exact {
        Some(i) => i.to_string(),
        None => format!("{value:.places$}"),
    };
    // Equal width: the wider of FIRST and LAST as they would print.
    let operand = |n: Num| match n {
        Num::Int(i) => i.to_string(),
        Num::Float(f, _) => format!("{f:.places$}"),
    };
    let width = if p.has("w") {
        operand(first).len().max(operand(last).len())
    } else {
        0
    };
    let mut out = String::new();
    let mut any = false;
    for (value, exact) in sequence(first, step, last) {
        if out.len() >= MAX_OUTPUT_BYTES {
            let mut limited = UtilOutput::ok(out);
            limited.stdout.truncate(MAX_OUTPUT_BYTES);
            limited.truncated = true;
            limited.stderr = format!("seq: output limited to {MAX_OUTPUT_BYTES} bytes\n");
            return Ok(limited);
        }
        if any {
            out.push_str(separator);
        }
        any = true;
        let mut text = show(value, exact);
        if let Some(format) = format {
            let r = crate::run("printf", &[format.to_string(), text], None, cwd);
            if r.code != 0 {
                let message = r
                    .stderr
                    .trim_end()
                    .trim_start_matches("printf: ")
                    .to_string();
                return Err(UtilError::usage(message));
            }
            text = r.stdout_lossy();
        } else if text.len() < width {
            let (sign, digits) = match text.strip_prefix('-') {
                Some(d) => ("-", d),
                None => ("", text.as_str()),
            };
            text = format!("{sign}{digits:0>w$}", w = width - sign.len());
        }
        out.push_str(&text);
    }
    if any {
        out.push('\n');
    }
    Ok(UtilOutput::ok(out))
}
