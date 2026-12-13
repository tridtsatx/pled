//! `printf`/`sprintf` formatting.

use super::value::Value;

#[derive(Default, Clone, Copy)]
struct Spec {
    minus: bool,
    plus: bool,
    space: bool,
    hash: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

/// Longest padded field or precision honoured, so `%1000000000d` cannot allocate gigabytes.
const MAX_FIELD: usize = 1 << 20;

pub(super) fn sprintf(fmt: &str, args: &[Value], convfmt: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    let mut next_arg = 0;
    let take = |next_arg: &mut usize| -> Result<Value, String> {
        let value = args
            .get(*next_arg)
            .cloned()
            .ok_or("not enough arguments to satisfy format string")?;
        *next_arg += 1;
        Ok(value)
    };
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut spec = Spec::default();
        let mut raw = String::from("%");
        while let Some(&f) = chars.peek() {
            match f {
                '-' => spec.minus = true,
                '+' => spec.plus = true,
                ' ' => spec.space = true,
                '#' => spec.hash = true,
                '0' => spec.zero = true,
                _ => break,
            }
            raw.push(f);
            chars.next();
        }
        if chars.peek() == Some(&'*') {
            chars.next();
            let w = take(&mut next_arg)?.to_num() as i64;
            spec.minus |= w < 0;
            spec.width = (w.unsigned_abs() as usize).min(MAX_FIELD);
        } else {
            spec.width = read_digits(&mut chars, &mut raw)
                .unwrap_or(0)
                .min(MAX_FIELD);
        }
        if chars.peek() == Some(&'.') {
            raw.push('.');
            chars.next();
            if chars.peek() == Some(&'*') {
                chars.next();
                let p = take(&mut next_arg)?.to_num() as i64;
                spec.precision = (p >= 0).then_some((p as usize).min(MAX_FIELD));
            } else {
                spec.precision = Some(
                    read_digits(&mut chars, &mut raw)
                        .unwrap_or(0)
                        .min(MAX_FIELD),
                );
            }
        }
        while matches!(chars.peek(), Some('h' | 'l' | 'L' | 'q' | 'j' | 'z' | 't')) {
            chars.next();
        }
        let Some(conv) = chars.next() else {
            out.push_str(&raw);
            break;
        };
        match conv {
            '%' => out.push('%'),
            'd' | 'i' => {
                let n = take(&mut next_arg)?.to_num();
                out.push_str(&fmt_int(n, &spec));
            }
            'o' | 'x' | 'X' | 'u' => {
                let n = take(&mut next_arg)?.to_num();
                out.push_str(&fmt_unsigned(n, conv, &spec));
            }
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' => {
                let n = take(&mut next_arg)?.to_num();
                out.push_str(&fmt_float(n, conv, &spec));
            }
            'c' => {
                let text = match take(&mut next_arg)? {
                    Value::Num(n) | Value::StrNum(_, n) => char::from_u32(n as u32)
                        .map(String::from)
                        .unwrap_or_default(),
                    other => other.to_str(convfmt).chars().take(1).collect(),
                };
                out.push_str(&pad(&text, &spec, false));
            }
            's' => {
                let text = take(&mut next_arg)?.to_str(convfmt);
                let text: String = match spec.precision {
                    Some(p) => text.chars().take(p).collect(),
                    None => text.to_string(),
                };
                out.push_str(&pad(&text, &spec, false));
            }
            other => {
                out.push_str(&raw);
                out.push(other);
            }
        }
    }
    Ok(out)
}

fn read_digits(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    raw: &mut String,
) -> Option<usize> {
    let mut value: Option<usize> = None;
    while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
        value = Some(
            value
                .unwrap_or(0)
                .saturating_mul(10)
                .saturating_add(d as usize),
        );
        if let Some(c) = chars.next() {
            raw.push(c);
        }
    }
    value
}

/// Pad `text` to the field width; `numeric` allows zero padding after the sign/prefix.
fn pad(text: &str, spec: &Spec, numeric: bool) -> String {
    let len = text.chars().count();
    if len >= spec.width {
        return text.to_string();
    }
    let fill = spec.width - len;
    if spec.minus {
        format!("{text}{}", " ".repeat(fill))
    } else if numeric && spec.zero {
        let split = text
            .find(|c: char| c != '+' && c != '-' && c != ' ')
            .map(|i| {
                if text[i..].starts_with("0x") || text[i..].starts_with("0X") {
                    i + 2
                } else {
                    i
                }
            })
            .unwrap_or(0);
        format!("{}{}{}", &text[..split], "0".repeat(fill), &text[split..])
    } else {
        format!("{}{text}", " ".repeat(fill))
    }
}

fn sign(negative: bool, spec: &Spec) -> &'static str {
    if negative {
        "-"
    } else if spec.plus {
        "+"
    } else if spec.space {
        " "
    } else {
        ""
    }
}

fn special(n: f64, spec: &Spec, upper: bool) -> Option<String> {
    if n.is_finite() {
        return None;
    }
    let word = if n.is_nan() { "nan" } else { "inf" };
    let word = if upper {
        word.to_uppercase()
    } else {
        word.to_string()
    };
    Some(pad(&format!("{}{word}", sign(n < 0.0, spec)), spec, false))
}

fn fmt_int(n: f64, spec: &Spec) -> String {
    if let Some(s) = special(n, spec, false) {
        return s;
    }
    let v = n.trunc() as i128;
    let mut digits = v.unsigned_abs().to_string();
    match spec.precision {
        Some(0) if v == 0 => digits.clear(),
        Some(p) if digits.len() < p => digits = format!("{}{digits}", "0".repeat(p - digits.len())),
        _ => {}
    }
    let text = format!("{}{digits}", sign(v < 0, spec));
    pad(
        &text,
        &Spec {
            zero: spec.zero && spec.precision.is_none(),
            ..*spec
        },
        true,
    )
}

fn fmt_unsigned(n: f64, conv: char, spec: &Spec) -> String {
    if let Some(s) = special(n, spec, false) {
        return s;
    }
    let t = n.trunc();
    let v: u64 = if t < 0.0 { (t as i64) as u64 } else { t as u64 };
    let mut digits = match conv {
        'o' => format!("{v:o}"),
        'x' => format!("{v:x}"),
        'X' => format!("{v:X}"),
        _ => v.to_string(),
    };
    match spec.precision {
        Some(0) if v == 0 => digits.clear(),
        Some(p) if digits.len() < p => digits = format!("{}{digits}", "0".repeat(p - digits.len())),
        _ => {}
    }
    if spec.hash && v != 0 {
        match conv {
            'o' if !digits.starts_with('0') => digits.insert(0, '0'),
            'x' => digits.insert_str(0, "0x"),
            'X' => digits.insert_str(0, "0X"),
            _ => {}
        }
    }
    pad(
        &digits,
        &Spec {
            zero: spec.zero && spec.precision.is_none(),
            ..*spec
        },
        true,
    )
}

fn fmt_float(n: f64, conv: char, spec: &Spec) -> String {
    let upper = conv.is_ascii_uppercase();
    if let Some(s) = special(n, spec, upper) {
        return s;
    }
    let precision = spec.precision.unwrap_or(6);
    let abs = n.abs();
    let mut body = match conv.to_ascii_lowercase() {
        'f' => {
            let mut s = format!("{abs:.precision$}");
            if spec.hash && precision == 0 {
                s.push('.');
            }
            s
        }
        'e' => fmt_exp(abs, precision, upper),
        _ => fmt_general(abs, precision, spec.hash, upper),
    };
    if upper {
        body = body.to_uppercase();
    }
    let text = format!("{}{body}", sign(n.is_sign_negative(), spec));
    pad(&text, spec, true)
}

/// `%e` body of a non-negative finite number: `d.ddde+XX`.
fn fmt_exp(abs: f64, precision: usize, upper: bool) -> String {
    let raw = format!("{abs:.precision$e}");
    let (mantissa, exp) = raw.split_once('e').unwrap_or((&raw, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let e = if upper { 'E' } else { 'e' };
    format!(
        "{mantissa}{e}{}{:02}",
        if exp < 0 { '-' } else { '+' },
        exp.abs()
    )
}

/// `%g` body of a non-negative finite number.
fn fmt_general(abs: f64, precision: usize, keep_zeros: bool, upper: bool) -> String {
    let p = precision.max(1);
    let raw = format!("{abs:.prec$e}", prec = p - 1);
    let exp: i32 = raw
        .split_once('e')
        .and_then(|(_, e)| e.parse().ok())
        .unwrap_or(0);
    if exp < -4 || exp >= p as i32 {
        let body = fmt_exp(abs, p - 1, upper);
        if keep_zeros {
            return body;
        }
        let (mantissa, rest) = body
            .split_once(['e', 'E'])
            .map_or((body.as_str(), ""), |(m, _)| (m, &body[m.len()..]));
        return format!("{}{rest}", strip_zeros(mantissa));
    }
    let decimals = (p as i32 - 1 - exp).max(0) as usize;
    let body = format!("{abs:.decimals$}");
    if keep_zeros {
        body
    } else {
        strip_zeros(&body).to_string()
    }
}

fn strip_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}
