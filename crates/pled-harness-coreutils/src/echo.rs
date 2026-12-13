//! `echo [-n] [-e] [-E] [STRING...]` and `printf FORMAT [ARG...]`.
//!
//! `echo` follows bash's builtin: escapes are only interpreted with `-e`. `printf` reuses
//! the format while arguments remain, like the C library and bash.

use std::path::Path;

use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "echo_tests.rs"]
mod echo_tests;

/// bash's `echo -e` and `printf %b` escapes.
fn expand_escapes(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('a') => out.push('\u{7}'),
            Some('b') => out.push('\u{8}'),
            Some('c') => break,
            Some('e') | Some('E') => out.push('\u{1b}'),
            Some('f') => out.push('\u{c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('v') => out.push('\u{b}'),
            Some('\\') => out.push('\\'),
            Some(c @ '0'..='7') => {
                let mut num = String::new();
                num.push(c);
                while num.len() < 3 {
                    match chars.peek() {
                        Some(d) if d.is_digit(8) => {
                            num.push(*d);
                            chars.next();
                        }
                        _ => break,
                    }
                }
                if let Some(ch) = u32::from_str_radix(&num, 8).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some('x') => {
                let mut num = String::new();
                while num.len() < 2 {
                    match chars.peek() {
                        Some(d) if d.is_ascii_hexdigit() => {
                            num.push(*d);
                            chars.next();
                        }
                        _ => break,
                    }
                }
                if let Some(ch) = u32::from_str_radix(&num, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `echo`: print the arguments joined by spaces.
pub fn echo(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    let mut rest = args;
    let (mut newline, mut escapes, mut no_escapes) = (true, false, false);
    while let Some(first) = rest.first() {
        match first.as_str() {
            "-n" => newline = false,
            "-e" => escapes = true,
            "-E" => no_escapes = true,
            _ => break,
        }
        rest = &rest[1..];
    }
    let joined = rest.join(" ");
    let text = if escapes && !no_escapes {
        expand_escapes(&joined)
    } else {
        joined
    };
    let mut out = text.into_bytes();
    if newline {
        out.push(b'\n');
    }
    Ok(UtilOutput::ok(out))
}

// ------------------------------------------------------------- printf

/// One argument, typed like the C library types it (numeric prefix wins).
enum Arg<'a> {
    Text(&'a str),
    Int(i64),
    Float(f64, &'a str),
}

/// An integer the way bash reads one: decimal, `0x` hex or leading-`0` octal, with a sign.
fn parse_c_int(text: &str) -> Option<i64> {
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let magnitude = if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else if body.len() > 1 && body.starts_with('0') {
        i64::from_str_radix(&body[1..], 8).ok()?
    } else {
        body.parse::<i64>().ok()?
    };
    Some(if negative { -magnitude } else { magnitude })
}

fn parse_arg(text: &str) -> Arg<'_> {
    let t = text.trim_start();
    let body = t.strip_prefix(['-', '+']).unwrap_or(t);
    let numeric = body.starts_with(|c: char| c.is_ascii_digit()) || body.starts_with('.');
    if numeric {
        if let Some(n) = parse_c_int(t) {
            return Arg::Int(n);
        }
        if let Ok(f) = t.parse::<f64>() {
            return Arg::Float(f, text);
        }
    }
    Arg::Text(text)
}

/// Longest leading integer of `text` (0 when there is none).
fn int_prefix(text: &str) -> i64 {
    let t = text.trim_start();
    let end = t
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || (*i == 0 && matches!(c, '-' | '+'))))
        .map_or(t.len(), |(i, _)| i);
    t[..end].parse().unwrap_or(0)
}

/// A conversion's integer value. As in bash, a leading quote gives the next character's
/// code, a float or other text is "invalid number" (reported, with the numeric prefix used).
fn as_int(arg: Option<&Arg>, errors: &mut Vec<String>) -> i64 {
    match arg {
        Some(Arg::Int(n)) => *n,
        Some(Arg::Float(f, raw)) => {
            errors.push(format!("{raw}: invalid number"));
            *f as i64
        }
        Some(Arg::Text(t)) => {
            if let Some(rest) = t.strip_prefix(['\'', '"']) {
                return rest.chars().next().map_or(0, |c| c as i64);
            }
            if !t.is_empty() {
                errors.push(format!("{t}: invalid number"));
            }
            int_prefix(t)
        }
        None => 0,
    }
}

fn as_float(arg: Option<&Arg>, errors: &mut Vec<String>) -> f64 {
    match arg {
        Some(Arg::Int(n)) => *n as f64,
        Some(Arg::Float(f, _)) => *f,
        Some(Arg::Text(t)) => {
            if let Some(rest) = t.strip_prefix(['\'', '"']) {
                return rest.chars().next().map_or(0.0, |c| c as u32 as f64);
            }
            if !t.is_empty() {
                errors.push(format!("{t}: invalid number"));
            }
            int_prefix(t) as f64
        }
        None => 0.0,
    }
}

fn as_text(arg: Option<&Arg>) -> String {
    match arg {
        Some(Arg::Text(t)) => (*t).to_string(),
        Some(Arg::Int(n)) => n.to_string(),
        Some(Arg::Float(_, raw)) => (*raw).to_string(),
        None => String::new(),
    }
}

fn pad(text: String, flags: &str, width: Option<usize>, numeric: bool) -> String {
    let Some(width) = width else { return text };
    let len = text.chars().count();
    if len >= width {
        return text;
    }
    let fill = width - len;
    if flags.contains('-') {
        format!("{text}{}", " ".repeat(fill))
    } else if flags.contains('0') && numeric {
        let (sign, rest) = match text.strip_prefix(['-', '+', ' ']) {
            Some(rest) => (&text[..1], rest),
            None => ("", text.as_str()),
        };
        format!("{sign}{}{rest}", "0".repeat(fill))
    } else {
        format!("{}{text}", " ".repeat(fill))
    }
}

fn format_one(
    spec: char,
    flags: &str,
    width: Option<usize>,
    precision: Option<usize>,
    arg: Option<&Arg>,
    errors: &mut Vec<String>,
) -> Result<String, UtilError> {
    let out = match spec {
        's' => {
            let mut text = as_text(arg);
            if let Some(p) = precision {
                text = text.chars().take(p).collect();
            }
            pad(text, flags, width, false)
        }
        'd' | 'i' => {
            let n = as_int(arg, errors);
            let text = if flags.contains('+') && n >= 0 {
                format!("+{n}")
            } else if flags.contains(' ') && n >= 0 {
                format!(" {n}")
            } else {
                n.to_string()
            };
            pad(text, flags, width, true)
        }
        'u' | 'o' | 'x' | 'X' => {
            let n = as_int(arg, errors) as u64;
            let text = match spec {
                'u' => n.to_string(),
                'o' => format!("{n:o}"),
                'x' => format!("{n:x}"),
                _ => format!("{n:X}"),
            };
            pad(text, flags, width, true)
        }
        'c' => as_text(arg)
            .chars()
            .next()
            .map(String::from)
            .unwrap_or_default(),
        'f' | 'F' => {
            let f = as_float(arg, errors);
            let text = match precision {
                Some(p) => format!("{f:.p$}"),
                None => format!("{f}"),
            };
            pad(text, flags, width, true)
        }
        'e' | 'E' => {
            let f = as_float(arg, errors);
            let text = match precision {
                Some(p) => format!("{f:.p$e}"),
                None => format!("{f:e}"),
            };
            let text = if spec == 'E' {
                text.to_uppercase()
            } else {
                text
            };
            pad(text, flags, width, true)
        }
        'g' | 'G' => {
            let f = as_float(arg, errors);
            let text = f.to_string();
            let text = if spec == 'G' {
                text.to_uppercase()
            } else {
                text
            };
            pad(text, flags, width, true)
        }
        'b' => expand_escapes(&as_text(arg)),
        'q' => {
            let text = as_text(arg);
            format!("'{}'", text.replace('\'', "'\\''"))
        }
        other => {
            return Err(UtilError::usage(format!(
                "unsupported format specifier '%{other}' (use %s %d %i %u %o %x %X %c %f %e %E %g %G %b %q %%)"
            )));
        }
    };
    Ok(out)
}

fn escape_char(c: char) -> Option<char> {
    Some(match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '\\' => '\\',
        'a' => '\u{7}',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'v' => '\u{b}',
        'e' => '\u{1b}',
        '0' => '\0',
        _ => return None,
    })
}

/// How many arguments one pass of `format` consumes.
fn count_conversions(format: &str) -> usize {
    let mut count = 0;
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '%' => {
                if chars.peek() == Some(&'%') {
                    chars.next();
                    continue;
                }
                count += 1;
                while let Some(&d) = chars.peek() {
                    if d.is_ascii_digit() || "-+ 0#.lhLzjtq".contains(d) {
                        chars.next();
                    } else {
                        break;
                    }
                }
                chars.next();
            }
            _ => {}
        }
    }
    count
}

fn render(
    format: &str,
    args: &[Arg],
    out: &mut String,
    errors: &mut Vec<String>,
) -> Result<(), UtilError> {
    let mut arg = args.iter();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next().and_then(escape_char) {
                Some(ch) => out.push(ch),
                None => out.push('\\'),
            },
            '%' => {
                if chars.peek() == Some(&'%') {
                    chars.next();
                    out.push('%');
                    continue;
                }
                let mut flags = String::new();
                while let Some(&f) = chars.peek() {
                    if "-+ 0#".contains(f) {
                        flags.push(f);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let mut digits = String::new();
                while let Some(&d) = chars.peek() {
                    if d.is_ascii_digit() {
                        digits.push(d);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let width: Option<usize> = digits.parse().ok();
                let precision: Option<usize> = if chars.peek() == Some(&'.') {
                    chars.next();
                    let mut digits = String::new();
                    while let Some(&d) = chars.peek() {
                        if d.is_ascii_digit() {
                            digits.push(d);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    Some(digits.parse().unwrap_or(0))
                } else {
                    None
                };
                // Length modifiers are accepted and ignored.
                if matches!(chars.peek(), Some('l' | 'h' | 'L' | 'z' | 'j' | 't' | 'q')) {
                    chars.next();
                }
                let Some(spec) = chars.next() else {
                    return Err(UtilError::usage("format ends with a lone '%'"));
                };
                if spec == '%' {
                    out.push('%');
                    continue;
                }
                let next = arg.next();
                out.push_str(&format_one(spec, &flags, width, precision, next, errors)?);
            }
            other => out.push(other),
        }
    }
    Ok(())
}

/// `printf FORMAT [ARG...]`: the format is reused while arguments remain.
pub fn printf(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    let Some((format, rest)) = args.split_first() else {
        return Err(UtilError::usage("missing format"));
    };
    let parsed: Vec<Arg<'_>> = rest.iter().map(|a| parse_arg(a)).collect();
    let per_pass = count_conversions(format);
    let mut out = String::new();
    let mut errors = Vec::new();
    if parsed.is_empty() || per_pass == 0 {
        render(format, &parsed, &mut out, &mut errors)?;
    } else {
        let mut offset = 0;
        loop {
            render(format, &parsed[offset..], &mut out, &mut errors)?;
            offset += per_pass;
            if offset >= parsed.len() {
                break;
            }
        }
    }
    // bash keeps going after a bad number (it prints 0) and exits 1 at the end.
    let mut result = UtilOutput::ok(out);
    if !errors.is_empty() {
        result.stderr = errors.iter().map(|e| format!("printf: {e}\n")).collect();
        result.code = 1;
    }
    Ok(result)
}
