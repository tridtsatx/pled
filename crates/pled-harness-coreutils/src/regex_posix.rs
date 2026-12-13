//! POSIX regex (BRE and ERE) to Rust-regex translation, shared by `sed`, `grep` and `expr`.
//!
//! Rust regex syntax is close to POSIX ERE but not the same, and BRE differs more: there
//! `( ) { } | + ?` are literals and `\( \) \{ \} \| \+ \?` are the operators. The
//! translation also covers the context rules of POSIX: `*` is literal at the start of an
//! expression or group, `^` is an anchor only at the start and `$` only at the end (BRE),
//! and a bracket expression has no escapes (a backslash is a plain character). `\< \>`
//! become `\b`. Back-references (`\1`..`\9`) are reported so the caller can pick a
//! back-tracking engine.

/// A translated pattern.
pub(crate) struct Translated {
    pub source: String,
    /// The pattern has `\1`..`\9`, which the Rust `regex` crate cannot match.
    pub backrefs: bool,
}

/// Translate POSIX basic-regex syntax into Rust regex syntax.
#[cfg(test)]
pub(crate) fn bre_to_rust(pattern: &str) -> String {
    translate(pattern, false, false).source
}

/// Translate a POSIX pattern (`extended` selects ERE). With `sed`, `\n` and `\t` inside a
/// bracket expression stand for newline and tab, as GNU sed reads them.
pub(crate) fn translate(pattern: &str, extended: bool, sed: bool) -> Translated {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut backrefs = false;
    let mut at_start = true;
    let mut in_interval = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        let was_start = at_start;
        at_start = false;
        match c {
            '\\' => match chars.get(i).copied() {
                Some(n @ ('(' | '|')) if !extended => {
                    out.push(n);
                    at_start = true;
                    i += 1;
                }
                Some(n @ (')' | '{' | '}' | '+' | '?')) if !extended => {
                    out.push(n);
                    i += 1;
                }
                Some('<' | '>') => {
                    out.push_str("\\b");
                    i += 1;
                }
                Some(n @ '1'..='9') => {
                    backrefs = true;
                    out.push('\\');
                    out.push(n);
                    i += 1;
                }
                Some(n) => {
                    out.push('\\');
                    out.push(n);
                    i += 1;
                }
                None => out.push_str("\\\\"),
            },
            '(' | '|' if extended => {
                out.push(c);
                at_start = true;
            }
            '*' | '+' | '?' if was_start => {
                out.push('\\');
                out.push(c);
            }
            ')' | '+' | '?' if extended => out.push(c),
            '{' if extended => {
                if is_interval(&chars[i..]) {
                    out.push('{');
                    in_interval = true;
                } else {
                    out.push_str("\\{");
                }
            }
            '}' if extended && in_interval => {
                out.push('}');
                in_interval = false;
            }
            '(' | ')' | '{' | '}' | '|' | '+' | '?' => {
                out.push('\\');
                out.push(c);
            }
            '*' => out.push('*'),
            '^' => {
                if extended || was_start {
                    out.push('^');
                    // `^*` is a literal star in a BRE.
                    at_start = was_start;
                } else {
                    out.push_str("\\^");
                }
            }
            '$' => {
                let rest = &chars[i..];
                let anchor = extended || rest.is_empty() || matches!(rest, ['\\', ')' | '|', ..]);
                out.push_str(if anchor { "$" } else { "\\$" });
            }
            '[' => bracket(&chars, &mut i, &mut out, sed),
            other => out.push(other),
        }
    }
    Translated {
        source: out,
        backrefs,
    }
}

/// Whether `rest` (the text after an ERE `{`) closes a valid interval: `n}`, `n,}`, `n,m}`
/// or `,m}`. Anything else makes the brace a literal, as in GNU.
fn is_interval(rest: &[char]) -> bool {
    let close = rest.iter().position(|c| *c == '}');
    let Some(close) = close else { return false };
    let body: String = rest[..close].iter().collect();
    let mut parts = body.splitn(2, ',');
    let low = parts.next().unwrap_or("");
    let high = parts.next();
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    match high {
        None => !low.is_empty() && digits(low),
        Some(high) => digits(low) && digits(high) && !(low.is_empty() && high.is_empty()),
    }
}

/// Copy a bracket expression starting after its `[`, making it valid for Rust: a
/// backslash, a nested `[`, `&` and `~` would otherwise be escapes or set operators.
fn bracket(chars: &[char], i: &mut usize, out: &mut String, sed: bool) {
    out.push('[');
    if chars.get(*i) == Some(&'^') {
        out.push('^');
        *i += 1;
    }
    if chars.get(*i) == Some(&']') {
        out.push_str("\\]");
        *i += 1;
    }
    while *i < chars.len() {
        let b = chars[*i];
        *i += 1;
        match b {
            ']' => {
                out.push(']');
                return;
            }
            '[' if matches!(chars.get(*i), Some(':' | '.' | '=')) => {
                // `[:alpha:]` style class: copy through its closing `:]`.
                let kind = chars[*i];
                out.push('[');
                while *i < chars.len() {
                    let d = chars[*i];
                    out.push(d);
                    *i += 1;
                    if d == ']' && chars.get(*i - 2) == Some(&kind) {
                        break;
                    }
                }
            }
            '[' => out.push_str("\\["),
            '\\' => match chars.get(*i) {
                Some('n') if sed => {
                    out.push_str("\\n");
                    *i += 1;
                }
                Some('t') if sed => {
                    out.push_str("\\t");
                    *i += 1;
                }
                _ => out.push_str("\\\\"),
            },
            '&' | '~' => {
                out.push('\\');
                out.push(b);
            }
            other => out.push(other),
        }
    }
}
