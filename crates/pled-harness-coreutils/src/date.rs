//! `date` and `sleep`.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Local, TimeZone, Utc};

use crate::args::{Flag, parse, sw};
use crate::{UtilError, UtilOutput, UtilResult};

/// The `+FORMAT` specifiers `date` accepts. chrono renders each the way GNU date does,
/// except `%Z`: chrono knows no zone abbreviations, so local time shows the offset (`+03:00`).
const SPECIFIERS: &str = "YymdHMSjaAbhBepsFTRDzZnt%";

const DEFAULT_FORMAT: &str = "%a %b %e %H:%M:%S %Z %Y";

fn check_format(format: &str) -> Result<(), UtilError> {
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        match chars.next() {
            Some(spec) if SPECIFIERS.contains(spec) => {}
            Some(other) => {
                return Err(UtilError::usage(format!(
                    "unsupported format specifier '%{other}'"
                )));
            }
            None => return Err(UtilError::usage("format ends with a lone '%'")),
        }
    }
    Ok(())
}

fn render<Tz: TimeZone>(now: DateTime<Tz>, format: &str) -> Result<String, UtilError>
where
    Tz::Offset: std::fmt::Display,
{
    let mut out = String::new();
    write!(out, "{}", now.format(format))
        .map_err(|_| UtilError::usage(format!("invalid format '{format}'")))?;
    out.push('\n');
    Ok(out)
}

/// `date [-u] [+FORMAT]`: local time, or UTC with `-u`.
pub fn date(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[sw("u", 'u', "utc")];
    let p = parse(args, SPEC, false)?;
    if p.operands.len() > 1 {
        return Err(UtilError::usage("expected at most one +FORMAT operand"));
    }
    let format = match p.operands.first() {
        Some(f) => f.strip_prefix('+').ok_or_else(|| {
            UtilError::usage(format!("invalid operand '{f}' (only +FORMAT is supported)"))
        })?,
        None => DEFAULT_FORMAT,
    };
    check_format(format)?;
    let out = if p.has("u") {
        render(Utc::now(), format)?
    } else {
        match crate::environ::zone()? {
            crate::environ::Zone::System => render(Local::now(), format)?,
            crate::environ::Zone::Fixed(offset) => {
                render(Utc::now().with_timezone(&offset), format)?
            }
        }
    };
    Ok(UtilOutput::ok(out))
}

/// A GNU time interval in seconds: a non-negative number (fractions accepted) with an
/// optional unit `s`, `m`, `h` or `d`, or `inf`/`infinity`. `None` when it is not one.
pub fn interval_seconds(text: &str) -> Option<f64> {
    let (number, scale) = match text.as_bytes().last()? {
        b's' => (&text[..text.len() - 1], 1.0),
        b'm' => (&text[..text.len() - 1], 60.0),
        b'h' => (&text[..text.len() - 1], 3600.0),
        b'd' => (&text[..text.len() - 1], 86_400.0),
        _ => (text, 1.0),
    };
    if number.eq_ignore_ascii_case("inf") || number.eq_ignore_ascii_case("infinity") {
        return Some(f64::INFINITY);
    }
    // Only digits and one point: Rust's parser also takes `1e3`, `nan` and `+1`.
    if number.is_empty()
        || !number.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || number.bytes().filter(|b| *b == b'.').count() > 1
        || number == "."
    {
        return None;
    }
    number.parse::<f64>().ok().map(|n| n * scale)
}

/// `sleep NUMBER[smhd]...` (fractions accepted; the intervals add up).
pub fn sleep(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    let p = parse(args, &[], false)?;
    if p.operands.is_empty() {
        return Err(UtilError::usage("missing operand"));
    }
    let mut total = 0.0f64;
    for text in &p.operands {
        let secs = interval_seconds(text)
            .ok_or_else(|| UtilError::usage(format!("invalid time interval '{text}'")))?;
        total += secs;
    }
    if !total.is_finite() {
        return Err(UtilError::usage("an endless sleep is not supported here"));
    }
    if total > 0.0 {
        std::thread::sleep(Duration::from_secs_f64(total));
    }
    Ok(UtilOutput::ok(""))
}

#[cfg(test)]
#[path = "date_tests.rs"]
mod date_tests;
